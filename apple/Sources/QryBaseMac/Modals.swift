import AppKit
import LocalAuthentication
import QryBaseKit
import SwiftUI

private func isDeviceAuthAvailable() -> Bool {
    LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
}

@discardableResult
private func requestBiometricOrDeviceAuth(reason: String, completion: @escaping @MainActor (Bool, String?) -> Void) -> LAContext? {
    let ctx = LAContext()
    var authError: NSError?
    if ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &authError) {
        ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, err in
            Task { @MainActor in
                completion(success, err?.localizedDescription)
            }
        }
        return ctx
    } else {
        Task { @MainActor in
            completion(false, authError?.localizedDescription ?? "Biometric/device authentication unavailable; type CONFIRM below.")
        }
        return nil
    }
}

struct SelfHostServerSheet: View {
    private enum CloudTab: String, CaseIterable, Identifiable {
        case account = "Account"
        case organizations = "Organizations"
        case teams = "Teams"
        case invitations = "Invitations"
        var id: String { rawValue }
    }

    @ObservedObject var state: QryBaseAppState
    @State private var activeTab: CloudTab = .account
    @State private var customOrigin: String = ""
    @State private var bearerTokenInput: String = ""
    @State private var selectedPassphraseScope: String = "personal"
    @State private var vaultPassphrase: String = ""
    @State private var newOrgName: String = ""
    @State private var newOrgSlug: String = ""
    @State private var newTeamName: String = ""
    @State private var newTeamSlug: String = ""
    @State private var newTeamOrgId: String = ""
    @State private var inviteKind: String = "org"
    @State private var inviteTargetId: String = ""
    @State private var inviteEmail: String = ""
    @State private var inviteRole: String = "editor"
    @State private var feedback: String = ""
    @State private var isError: Bool = false
    @State private var showSelfHostEditor: Bool = false
    @State private var showTokenFallback: Bool = false
    @State private var hoverGoogle: Bool = false
    @State private var hoverEmail: Bool = false

    private var t: QryBaseTheme { state.theme }

    private var serverDisplayHost: String {
        URL(string: state.cloudOrigin)?.host ?? state.cloudOrigin
    }

    var body: some View {
        ZStack(alignment: .topTrailing) {
            if state.cloudSignedIn {
                signedInWorkspaceBody
                    .padding(.horizontal, 22)
                    .padding(.top, 20)
                    .padding(.bottom, 18)
            } else {
                signedOutAuthBody
                    .padding(.horizontal, 26)
                    .padding(.top, 26)
                    .padding(.bottom, 20)
            }

            QBModalCloseButton(theme: t) { state.showSelfHostModal = false }
                .padding(14)
        }
        .frame(width: state.cloudSignedIn ? 610 : 430)
        .background(t.panel)
        .tint(QryBasePalette.brandEmerald)
        .onAppear {
            customOrigin = state.isSelfHosted ? state.cloudOrigin : ""
            showSelfHostEditor = state.isSelfHosted
            if state.cloudSignedIn {
                Task { await state.refreshCloudWorkspaceAsync() }
            }
        }
    }

    // MARK: - 2026 Signed-Out Auth Hero (Matches TermBase 1:1)

    @ViewBuilder
    private var signedOutAuthBody: some View {
        VStack(spacing: 16) {
            VStack(spacing: 10) {
                QryBaseAppMark(size: 48)
                VStack(spacing: 4) {
                    Text("Sign in to QryBase")
                        .font(.system(size: 20, weight: .bold))
                        .foregroundStyle(t.text)
                    Text("Sync encrypted database connections, saved queries, and team vaults across all your devices.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.muted)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 6)
                }
            }
            .padding(.top, 4)

            if !feedback.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: isError ? "exclamationmark.circle.fill" : "checkmark.circle.fill")
                        .font(.system(size: 12))
                    Text(feedback)
                        .font(.system(size: 12))
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(isError ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background((isError ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald).opacity(0.11))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            VStack(spacing: 10) {
                Button {
                    if let url = state.beginCloudOAuthSignIn(provider: "google") {
                        NSWorkspace.shared.open(url)
                        feedback = "Complete Google sign-in in your browser — QryBase will connect automatically."
                        isError = false
                    }
                } label: {
                    HStack(spacing: 10) {
                        QBGoogleLogoMark(size: 16)
                        Text("Continue with Google")
                            .font(.system(size: 13.5, weight: .semibold))
                    }
                    .foregroundStyle(Color(white: 0.08))
                    .frame(maxWidth: .infinity)
                    .frame(height: 40)
                    .background(
                        state.isDarkMode
                            ? Color(white: hoverGoogle ? 1.0 : 0.95)
                            : Color(white: hoverGoogle ? 0.97 : 1.0)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .stroke(state.isDarkMode ? Color.clear : t.border, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .onHover { hoverGoogle = $0 }

                HStack(spacing: 10) {
                    Rectangle().fill(t.border.opacity(0.8)).frame(height: 1)
                    Text("or")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(t.muted)
                    Rectangle().fill(t.border.opacity(0.8)).frame(height: 1)
                }
                .padding(.vertical, 2)

                Button {
                    if let url = state.beginCloudOAuthSignIn(provider: nil) {
                        NSWorkspace.shared.open(url)
                        feedback = "Complete sign-in in your browser — QryBase will connect automatically."
                        isError = false
                    }
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: "envelope.fill")
                            .font(.system(size: 12.5))
                            .foregroundStyle(QryBasePalette.brandEmerald)
                        Text("Continue with Email or Passkey")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(t.text)
                        Spacer(minLength: 4)
                        Image(systemName: "arrow.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                    .padding(.horizontal, 14)
                    .frame(maxWidth: .infinity)
                    .frame(height: 40)
                    .background(hoverEmail ? t.hover : t.canvas)
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .stroke(hoverEmail ? t.muted.opacity(0.6) : t.border, lineWidth: 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .onHover { hoverEmail = $0 }

                HStack(spacing: 5) {
                    Text("New to QryBase?")
                        .foregroundStyle(t.muted)
                    Button {
                        let urlStr = state.isSelfHosted ? "\(state.cloudOrigin)/portal.html" : "https://account.qrybase.dev/?mode=register"
                        if let url = URL(string: urlStr) { NSWorkspace.shared.open(url) }
                    } label: {
                        Text("Create a free account")
                            .fontWeight(.semibold)
                            .foregroundStyle(QryBasePalette.brandEmerald)
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
                .font(.system(size: 12))
                .padding(.top, 2)
            }

            // Quiet Collapsible Self-Hosted Server Disclosure
            selfHostDisclosureSection

            // Quiet Optional Token Fallback (for headless / air-gapped environments)
            VStack(spacing: 6) {
                Button {
                    withAnimation(.easeInOut(duration: 0.15)) { showTokenFallback.toggle() }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "key")
                            .font(.system(size: 10.5))
                        Text(showTokenFallback ? "Hide API token sign-in" : "Sign in with an API token instead")
                        Spacer()
                        Image(systemName: showTokenFallback ? "chevron.up" : "chevron.down")
                            .font(.system(size: 9))
                    }
                    .font(.system(size: 11))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 4)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()

                if showTokenFallback {
                    HStack(spacing: 8) {
                        QBTextInputField(placeholder: "Paste access token", text: $bearerTokenInput, icon: "key.fill", isSecure: true, mono: true, theme: t)
                        Button("Connect") {
                            let tok = bearerTokenInput
                            Task {
                                do {
                                    try await state.signInCloudWithTokenAsync(tok)
                                    bearerTokenInput = ""
                                    feedback = state.lastSyncMessage
                                    isError = false
                                } catch {
                                    feedback = error.localizedDescription
                                    isError = true
                                }
                            }
                        }
                        .buttonStyle(QBPrimaryEmeraldButtonStyle())
                        .disabled(bearerTokenInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || state.isSyncingCloud)
                    }
                }
            }

            HStack(spacing: 12) {
                HStack(spacing: 4) {
                    Image(systemName: "lock.fill")
                        .font(.system(size: 9.5))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                    Text("End-to-end encrypted")
                        .font(.system(size: 10.5))
                        .foregroundStyle(t.muted)
                }
                Spacer()
                Button {
                    if let url = URL(string: "https://pixelhaven.mv/") { NSWorkspace.shared.open(url) }
                } label: {
                    HStack(spacing: 5) {
                        PixelHavenLogoMark().frame(width: 12, height: 12)
                        Text("Pixel Haven")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
            }
            .padding(.top, 2)
        }
    }

    // MARK: - 2026 Signed-In Account, Organizations & Teams Workspace

    @ViewBuilder
    private var signedInWorkspaceBody: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                ZStack {
                    Circle()
                        .fill(QryBasePalette.brandEmerald.opacity(0.18))
                        .overlay(Circle().stroke(QryBasePalette.brandEmerald.opacity(0.45), lineWidth: 1.5))
                        .frame(width: 40, height: 40)
                    Text(String((state.accountEmail ?? "QB").prefix(2)).uppercased())
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 7) {
                        Text(state.accountEmail ?? "QryBase Account")
                            .font(.system(size: 15, weight: .bold))
                            .foregroundStyle(t.text)
                        HStack(spacing: 4) {
                            Circle().fill(QryBasePalette.brandEmerald).frame(width: 6, height: 6)
                            Text("Synced")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(QryBasePalette.brandEmerald.opacity(0.14))
                        .clipShape(Capsule())
                    }
                    Text("\(serverDisplayHost) · \(state.cloudOrganizations.count) org(s) · \(state.cloudTeams.count) team(s)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                }
                Spacer(minLength: 32)
                if state.isSyncingCloud {
                    ProgressView().controlSize(.small).padding(.trailing, 24)
                }
            }

            HStack(spacing: 5) {
                ForEach(CloudTab.allCases) { tab in
                    let selected = activeTab == tab
                    Button {
                        activeTab = tab
                    } label: {
                        HStack(spacing: 4) {
                            Text(tab.rawValue)
                                .font(.system(size: 12, weight: selected ? .semibold : .medium))
                            if tab == .invitations && !state.cloudIncomingInvitations.isEmpty {
                                Text("\(state.cloudIncomingInvitations.count)")
                                    .font(.system(size: 10, weight: .bold))
                                    .foregroundStyle(.black)
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1)
                                    .background(QryBasePalette.brandEmerald)
                                    .clipShape(Capsule())
                            }
                        }
                        .foregroundStyle(selected ? t.text : t.muted)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(selected ? t.canvas : Color.clear)
                        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(selected ? t.border : Color.clear, lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
                Spacer()
            }
            .padding(3)
            .background(t.toolbar)
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(t.border, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))

            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    switch activeTab {
                    case .account:
                        accountAndSyncTab
                    case .organizations:
                        organizationsTab
                    case .teams:
                        teamsTab
                    case .invitations:
                        invitationsTab
                    }
                }
            }
            .frame(height: 300)

            if !feedback.isEmpty {
                Text(feedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isError ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
            }

            HStack {
                Button("Open Web Portal ↗") {
                    let urlStr = state.isSelfHosted ? "\(state.cloudOrigin)/portal.html" : "https://account.qrybase.dev"
                    if let url = URL(string: urlStr) { NSWorkspace.shared.open(url) }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Spacer()
                Button {
                    Task {
                        await state.syncAllVaultsAsync()
                        feedback = state.lastSyncMessage
                        isError = false
                    }
                } label: {
                    Label("Sync All Vaults", systemImage: "arrow.triangle.2.circlepath")
                }
                .buttonStyle(QBPrimaryEmeraldButtonStyle())
                .disabled(state.isSyncingCloud)
            }
        }
    }

    @ViewBuilder
    private var selfHostDisclosureSection: some View {
        VStack(spacing: 8) {
            Button {
                withAnimation(.easeInOut(duration: 0.16)) { showSelfHostEditor.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: state.isSelfHosted ? "server.rack" : "cloud")
                        .font(.system(size: 11))
                        .foregroundStyle(state.isSelfHosted ? QryBasePalette.brandEmerald : t.muted)
                    Text(state.isSelfHosted ? "Self-hosted · \(serverDisplayHost)" : "QryBase Cloud")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(t.muted)
                    Spacer()
                    HStack(spacing: 4) {
                        Text(showSelfHostEditor ? "Hide" : "Self-hosted?")
                        Image(systemName: showSelfHostEditor ? "chevron.up" : "chevron.down")
                            .font(.system(size: 9, weight: .semibold))
                    }
                    .font(.system(size: 11))
                    .foregroundStyle(t.text.opacity(0.8))
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 8)
                .background(t.toolbar)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(t.border.opacity(0.85), lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()

            if showSelfHostEditor {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        QBTextInputField(placeholder: "https://qrybase.company.internal", text: $customOrigin, icon: "link", mono: true, theme: t) {
                            applyCustomOrigin()
                        }
                        Button("Connect") { applyCustomOrigin() }
                            .buttonStyle(QBPrimaryEmeraldButtonStyle())
                    }
                    if state.isSelfHosted {
                        Button("Reset to QryBase Cloud (api.qrybase.dev)") {
                            customOrigin = ""
                            state.cloudOrigin = "https://api.qrybase.dev"
                            state.isSelfHosted = false
                            feedback = "Switched to QryBase Cloud."
                            isError = false
                        }
                        .buttonStyle(.plain)
                        .focusEffectDisabled()
                        .font(.system(size: 11))
                        .foregroundStyle(t.muted)
                    }
                }
                .padding(10)
                .background(t.toolbar.opacity(0.65))
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }

    private func applyCustomOrigin() {
        let trimmed = customOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            state.cloudOrigin = "https://api.qrybase.dev"
            state.isSelfHosted = false
            feedback = "Switched to QryBase Cloud."
            isError = false
        } else if let normalized = QryBaseAppState.validateServerOrigin(trimmed) {
            state.cloudOrigin = normalized
            state.isSelfHosted = (normalized != "https://api.qrybase.dev")
            feedback = "Connected to \(normalized)"
            isError = false
        } else {
            feedback = "Server URL must use https:// with no path."
            isError = true
        }
    }

    @ViewBuilder
    private var accountAndSyncTab: some View {
        HStack(spacing: 8) {
            Button("Refresh Workspace") {
                Task { await state.refreshCloudWorkspaceAsync() }
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            Spacer()
            Button("Sign Out", role: .destructive) {
                state.signOutCloud()
                feedback = "Signed out."
                isError = false
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
        }

        VStack(alignment: .leading, spacing: 8) {
            Text("Encrypted Vault Passphrase")
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(t.text)
            Text("Unlock a Personal, Organization, or Team vault on this Mac to sync encrypted connection passwords with your teammates.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            HStack(spacing: 8) {
                let selectedLabel = state.availableSyncVaults.first(where: { $0.scope == selectedPassphraseScope }).map {
                    "\($0.label)\(state.hasVaultKey(for: $0.scope) ? " ✓" : "")"
                } ?? "Personal Vault"
                QBSelectMenu(title: selectedLabel, icon: "lock.shield", theme: t, width: 175, height: 34) {
                    ForEach(state.availableSyncVaults) { v in
                        Button("\(v.label)\(state.hasVaultKey(for: v.scope) ? " ✓" : "")") {
                            selectedPassphraseScope = v.scope
                        }
                    }
                }

                QBTextInputField(placeholder: "Vault passphrase", text: $vaultPassphrase, icon: "key.fill", isSecure: true, theme: t)

                Button("Unlock") {
                    let pass = vaultPassphrase
                    let sc = selectedPassphraseScope
                    Task {
                        do {
                            try await state.setVaultPassphraseAsync(scope: sc, passphrase: pass)
                            vaultPassphrase = ""
                            feedback = "Unlocked encrypted vault key for \(state.syncVaultDisplayLabel(for: sc))."
                            isError = false
                        } catch {
                            feedback = error.localizedDescription
                            isError = true
                        }
                    }
                }
                .buttonStyle(QBPrimaryEmeraldButtonStyle())
                .disabled(vaultPassphrase.isEmpty)
            }
        }
        .padding(12)
        .background(t.canvas)
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(t.border, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

        selfHostDisclosureSection
    }

    @ViewBuilder
    private var organizationsTab: some View {
        Text("Create Organization")
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(t.text)
        HStack(spacing: 8) {
            QBTextInputField(placeholder: "Organization name (e.g. PixelHaven)", text: $newOrgName, theme: t)
            QBTextInputField(placeholder: "slug", text: $newOrgSlug, mono: true, theme: t)
                .frame(width: 150)
            Button("Create") {
                let n = newOrgName; let s = newOrgSlug
                Task {
                    do {
                        try await state.createOrganizationAsync(name: n, slug: s)
                        newOrgName = ""; newOrgSlug = ""
                        feedback = "Created organization \"\(n)\"."
                        isError = false
                    } catch {
                        feedback = error.localizedDescription; isError = true
                    }
                }
            }
            .buttonStyle(QBPrimaryEmeraldButtonStyle())
            .disabled(newOrgName.trimmingCharacters(in: .whitespaces).isEmpty || newOrgSlug.trimmingCharacters(in: .whitespaces).isEmpty)
        }

        if state.cloudOrganizations.isEmpty {
            Text("No organizations yet.")
                .font(.system(size: 12))
                .foregroundStyle(t.muted)
                .padding(.top, 6)
        } else {
            ForEach(state.cloudOrganizations) { org in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(org.name) (\(org.slug))")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(t.text)
                        Text("Role: \(org.role) · \(org.member_count ?? 1) member(s) · \(org.team_count ?? 0) team(s)")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                    Button("Invite…") {
                        inviteKind = "org"
                        inviteTargetId = org.organization_id
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
                .padding(10)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }

        if inviteKind == "org" && !inviteTargetId.isEmpty {
            inviteBar(label: "Invite Member to Organization")
        }
    }

    @ViewBuilder
    private var teamsTab: some View {
        Text("Create Team")
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(t.text)
        HStack(spacing: 8) {
            QBTextInputField(placeholder: "Team name", text: $newTeamName, theme: t)
            QBTextInputField(placeholder: "slug", text: $newTeamSlug, mono: true, theme: t)
                .frame(width: 118)
            let parentTitle = state.cloudOrganizations.first(where: { $0.organization_id == newTeamOrgId }).map { "Org: \($0.name)" } ?? "Standalone"
            QBSelectMenu(title: parentTitle, theme: t, width: 132, height: 34) {
                Button("Standalone") { newTeamOrgId = "" }
                ForEach(state.cloudOrganizations.filter { $0.role == "owner" || $0.role == "admin" }) { org in
                    Button("Org: \(org.name)") { newTeamOrgId = org.organization_id }
                }
            }
            Button("Create") {
                let n = newTeamName; let s = newTeamSlug; let oid = newTeamOrgId
                Task {
                    do {
                        try await state.createTeamAsync(name: n, slug: s, orgId: oid)
                        newTeamName = ""; newTeamSlug = ""
                        feedback = "Created team \"\(n)\"."
                        isError = false
                    } catch {
                        feedback = error.localizedDescription; isError = true
                    }
                }
            }
            .buttonStyle(QBPrimaryEmeraldButtonStyle())
            .disabled(newTeamName.trimmingCharacters(in: .whitespaces).isEmpty || newTeamSlug.trimmingCharacters(in: .whitespaces).isEmpty)
        }

        if state.cloudTeams.isEmpty {
            Text("No teams yet.")
                .font(.system(size: 12))
                .foregroundStyle(t.muted)
                .padding(.top, 6)
        } else {
            ForEach(state.cloudTeams) { team in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(team.name) (\(team.slug))")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(t.text)
                        Text("Encrypted team vault")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                    Button("Invite…") {
                        inviteKind = "team"
                        inviteTargetId = team.team_id
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
                .padding(10)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }

        if inviteKind == "team" && !inviteTargetId.isEmpty {
            inviteBar(label: "Invite Member to Team")
        }
    }

    @ViewBuilder
    private var invitationsTab: some View {
        if state.cloudIncomingInvitations.isEmpty {
            Text("No pending invitations for \(state.accountEmail ?? "your account").")
                .font(.system(size: 12))
                .foregroundStyle(t.muted)
        } else {
            ForEach(state.cloudIncomingInvitations) { inv in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(inv.target_name) (\(inv.kind.capitalized))")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(t.text)
                        Text("Role: \(inv.role)\(inv.invited_by_email.map { " · Invited by \($0)" } ?? "")")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                    Button("Decline") {
                        Task {
                            do {
                                try await state.respondInvitationAsync(kind: inv.kind, invitationId: inv.invitation_id, action: "decline")
                                feedback = "Declined invitation to \(inv.target_name)."
                                isError = false
                            } catch {
                                feedback = error.localizedDescription; isError = true
                            }
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    Button("Accept") {
                        Task {
                            do {
                                try await state.respondInvitationAsync(kind: inv.kind, invitationId: inv.invitation_id, action: "accept")
                                feedback = "Joined \(inv.target_name)!"
                                isError = false
                            } catch {
                                feedback = error.localizedDescription; isError = true
                            }
                        }
                    }
                    .buttonStyle(QBPrimaryEmeraldButtonStyle())
                }
                .padding(10)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(QryBasePalette.brandEmerald.opacity(0.35), lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    @ViewBuilder
    private func inviteBar(label: String) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(label)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(QryBasePalette.brandEmerald)
            HStack(spacing: 8) {
                QBTextInputField(placeholder: "teammate@company.com", text: $inviteEmail, icon: "envelope", theme: t)
                QBSelectMenu(title: inviteRole.capitalized, theme: t, width: 98, height: 34) {
                    Button("Editor") { inviteRole = "editor" }
                    Button("Admin") { inviteRole = "admin" }
                    Button("Viewer") { inviteRole = "viewer" }
                }
                Button("Send Invite") {
                    let k = inviteKind; let tid = inviteTargetId; let em = inviteEmail; let rl = inviteRole
                    Task {
                        do {
                            try await state.inviteMemberAsync(kind: k, targetId: tid, email: em, role: rl)
                            inviteEmail = ""
                            feedback = "Invited \(em) as \(rl)."
                            isError = false
                        } catch {
                            feedback = error.localizedDescription; isError = true
                        }
                    }
                }
                .buttonStyle(QBPrimaryEmeraldButtonStyle())
                .disabled(inviteEmail.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(11)
        .background(t.canvas)
        .overlay(RoundedRectangle(cornerRadius: 9).stroke(QryBasePalette.brandEmerald.opacity(0.35), lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 9))
    }
}

struct ImportConnectionsSheet: View {
    private enum ImportSourceTab: String, CaseIterable, Identifiable {
        case url = "URL"
        case tablePlus = "TablePlus"
        case redpanda = "Redpanda"
        case lenses = "Lenses.io"
        case properties = "Kafka .properties"

        var id: String { rawValue }
    }

    @ObservedObject var state: QryBaseAppState
    @State private var activeTab: ImportSourceTab = .redpanda
    @State private var urlInput: String = ""
    @State private var customName: String = ""
    @State private var plistXML: String = ""
    @State private var redpandaConfig: String = ""
    @State private var lensesConfig: String = ""
    @State private var propertiesConfig: String = ""
    @State private var feedback: String = ""
    @State private var isError: Bool = false

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(QryBasePalette.brandEmerald.opacity(0.14))
                        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(QryBasePalette.brandEmerald.opacity(0.32), lineWidth: 1))
                        .frame(width: 36, height: 36)
                    Image(systemName: "square.and.arrow.down")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Import Connections")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(t.text)
                    Text("Import from Redpanda, Lenses.io, Kafka properties, TablePlus, or a database URL.")
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted)
                }
                Spacer()
                QBModalCloseButton(theme: t) { state.showImportModal = false }
            }

            HStack(spacing: 4) {
                ForEach(ImportSourceTab.allCases) { tab in
                    let selected = (activeTab == tab)
                    Button {
                        activeTab = tab
                        feedback = ""
                        isError = false
                    } label: {
                        Text(tab.rawValue)
                            .font(.system(size: 11.5, weight: selected ? .semibold : .medium))
                            .foregroundStyle(selected ? t.text : t.muted)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 6)
                            .background(selected ? t.canvas : Color.clear)
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .stroke(selected ? t.border : Color.clear, lineWidth: 1)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()
                }
                Spacer()
            }
            .padding(3)
            .background(t.toolbar)
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(t.border, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))

            switch activeTab {
            case .url:
                VStack(alignment: .leading, spacing: 8) {
                    Text("Connection URL (postgres://, mysql://, sqlite://, redis://, kafka://, kafkas://)")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(t.text)
                    HStack(spacing: 8) {
                        QBTextInputField(placeholder: "kafkas://user@broker:9092?sasl=SCRAM-SHA-256", text: $urlInput, icon: "link", mono: true, theme: t)
                        QBTextInputField(placeholder: "Name (optional)", text: $customName, theme: t)
                            .frame(width: 155)
                    }
                }
            case .tablePlus:
                configEditorSection(
                    title: "TablePlus Connections.plist (XML)",
                    chooseTitle: "Choose File…",
                    placeholderHint: "Drop or choose your TablePlus Connections.plist file, or paste its XML below.",
                    text: $plistXML
                )
            case .redpanda:
                configEditorSection(
                    title: "Redpanda Console YAML or rpk Profile",
                    chooseTitle: "Choose YAML…",
                    placeholderHint: "Supports Redpanda Console console.yaml and rpk.yaml single or multi-profile configs.",
                    text: $redpandaConfig
                )
            case .lenses:
                configEditorSection(
                    title: "Lenses.io Kafka Connection Export",
                    chooseTitle: "Choose JSON / YAML…",
                    placeholderHint: "Supports lenses-cli export connections YAML and Lenses REST API JSON.",
                    text: $lensesConfig
                )
            case .properties:
                configEditorSection(
                    title: "Apache Kafka client.properties",
                    chooseTitle: "Choose .properties…",
                    placeholderHint: "Supports Confluent Cloud, AWS MSK, Aiven, Strimzi, and Apache Kafka properties.",
                    text: $propertiesConfig
                )
            }

            if !feedback.isEmpty {
                Text(feedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isError ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
            }

            HStack(spacing: 8) {
                Button {
                    if let clip = NSPasteboard.general.string(forType: .string) {
                        switch activeTab {
                        case .url: urlInput = clip.trimmingCharacters(in: .whitespacesAndNewlines)
                        case .tablePlus: plistXML = clip
                        case .redpanda: redpandaConfig = clip
                        case .lenses: lensesConfig = clip
                        case .properties: propertiesConfig = clip
                        }
                    }
                } label: {
                    Label("Paste Clipboard", systemImage: "doc.on.clipboard")
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                Spacer()

                Button("Cancel") { state.showImportModal = false }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                Button(primaryActionTitle) {
                    performImport()
                }
                .buttonStyle(QBPrimaryEmeraldButtonStyle())
                .disabled(currentInputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 620)
        .background(t.panel)
        .tint(QryBasePalette.brandEmerald)
    }

    private var currentInputText: String {
        switch activeTab {
        case .url: return urlInput
        case .tablePlus: return plistXML
        case .redpanda: return redpandaConfig
        case .lenses: return lensesConfig
        case .properties: return propertiesConfig
        }
    }

    private var primaryActionTitle: String {
        switch activeTab {
        case .url: return "Import URL"
        case .tablePlus: return "Import TablePlus"
        case .redpanda: return "Import Redpanda"
        case .lenses: return "Import Lenses.io"
        case .properties: return "Import Properties"
        }
    }

    @ViewBuilder
    private func configEditorSection(
        title: String,
        chooseTitle: String,
        placeholderHint: String,
        text: Binding<String>
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(t.text)
                Spacer()
                Button(chooseTitle) {
                    let panel = NSOpenPanel()
                    panel.title = chooseTitle
                    panel.canChooseFiles = true
                    panel.canChooseDirectories = false
                    if panel.runModal() == .OK, let url = panel.url {
                        if let raw = try? String(contentsOf: url, encoding: .utf8) {
                            text.wrappedValue = raw
                            feedback = "Loaded \(url.lastPathComponent)"
                            isError = false
                        } else {
                            feedback = "Unable to read UTF-8 file \(url.lastPathComponent)."
                            isError = true
                        }
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
            Text(placeholderHint)
                .font(.system(size: 11))
                .foregroundStyle(t.muted)
            TextEditor(text: text)
                .font(.system(size: 11, design: .monospaced))
                .frame(height: 150)
                .scrollContentBackground(.hidden)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
                .cornerRadius(6)
        }
    }

    private func performImport() {
        do {
            switch activeTab {
            case .url:
                try state.importURLString(urlInput, name: customName)
                feedback = "Imported URL cleanly."
                isError = false
                urlInput = ""
                customName = ""
                state.showImportModal = false
            case .tablePlus:
                let count = try state.importTablePlusXML(plistXML)
                feedback = "Imported \(count) TablePlus connection(s)."
                isError = false
                if count > 0 { state.showImportModal = false }
            case .redpanda:
                let res = try state.importKafkaConfig(redpandaConfig, format: "redpanda", defaultName: customName)
                feedback = res.hadPassword
                    ? "Imported \(res.count) Redpanda connection(s). Enter SASL password when connecting."
                    : "Imported \(res.count) Redpanda connection(s)."
                isError = false
                if res.count > 0 { state.showImportModal = false }
            case .lenses:
                let res = try state.importKafkaConfig(lensesConfig, format: "lenses", defaultName: customName)
                feedback = res.hadPassword
                    ? "Imported \(res.count) Lenses.io Kafka connection(s). Enter SASL password when connecting."
                    : "Imported \(res.count) Lenses.io Kafka connection(s)."
                isError = false
                if res.count > 0 { state.showImportModal = false }
            case .properties:
                let res = try state.importKafkaConfig(propertiesConfig, format: "properties", defaultName: customName)
                feedback = res.hadPassword
                    ? "Imported \(res.count) Kafka connection(s). Enter SASL password when connecting."
                    : "Imported \(res.count) Kafka connection(s)."
                isError = false
                if res.count > 0 { state.showImportModal = false }
            }
        } catch {
            feedback = error.localizedDescription
            isError = true
        }
    }
}

struct CommitPreviewSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var typedConfirm: String = ""
    @State private var authFeedback: String = ""
    @State private var authContext: LAContext? = nil
    @State private var authAttemptID: UUID? = nil
    @State private var isAuthenticating: Bool = false

    private var t: QryBaseTheme { state.theme }

    private var requiresBiometric: Bool {
        state.previewPlan?.strictest_safe_mode.action == "require_biometric"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("SQL Preview & Safe Mode Gate")
                .font(.headline)
                .foregroundStyle(t.text)

            if let plan = state.previewPlan {
                HStack(spacing: 8) {
                    Image(systemName: "shield.lefthalf.filled")
                        .foregroundStyle(plan.strictest_safe_mode.action == "allow" ? t.emerald : Color(hex: 0xD97706))
                    Text("Safe Mode: \(plan.strictest_safe_mode.action.uppercased()) — \(plan.strictest_safe_mode.reason)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                }

                ScrollView {
                    Text(plan.statements.joined(separator: "\n"))
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                }
                .frame(height: 180)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
                .cornerRadius(6)
            }

            if requiresBiometric && !isDeviceAuthAvailable() {
                QBTextInputField(placeholder: "Device authentication unavailable — type CONFIRM to authorize", text: $typedConfirm, icon: "shield", mono: true, theme: t)
            }

            if !authFeedback.isEmpty {
                Text(authFeedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            } else if state.isErrorStatus && !state.statusMessage.isEmpty {
                Text(state.statusMessage)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Button("Discard All") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.discardStagedChanges()
                    state.showCommitPreviewModal = false
                }
                Spacer()
                Button("Cancel") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.showCommitPreviewModal = false
                }
                if requiresBiometric {
                    let canAuth = isDeviceAuthAvailable()
                    Button(canAuth ? "Authenticate & Commit" : "Commit (Confirmed)") {
                        if canAuth {
                            guard !isAuthenticating else { return }
                            let targetSession = state.sessionHandle
                            let targetTable = state.activeTable
                            let targetSchema = state.activeTableSchema
                            let attemptID = UUID()
                            authContext?.invalidate()
                            authAttemptID = attemptID
                            isAuthenticating = true
                            authContext = requestBiometricOrDeviceAuth(reason: "Authorize QryBase Guarded Safe Mode commit") { ok, errMsg in
                                guard authAttemptID == attemptID else { return }
                                isAuthenticating = false
                                authContext = nil
                                authAttemptID = nil
                                guard state.showCommitPreviewModal,
                                      state.sessionHandle == targetSession,
                                      state.activeTable == targetTable,
                                      state.activeTableSchema == targetSchema else { return }
                                if ok {
                                    authFeedback = ""
                                    Task { await state.confirmCommitStagedAsync(biometricVerified: true) }
                                } else {
                                    authFeedback = errMsg ?? "Authentication cancelled."
                                }
                            }
                        } else if typedConfirm.trimmingCharacters(in: .whitespaces) == "CONFIRM" {
                            authFeedback = ""
                            Task { await state.confirmCommitStagedAsync(biometricVerified: true) }
                        } else {
                            authFeedback = "Type CONFIRM above to authorize this guarded commit."
                        }
                    }
                    .disabled(isAuthenticating || state.isBusy)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                } else {
                    Button(state.isBusy ? "Committing…" : "Commit Transaction") {
                        Task { await state.confirmCommitStagedAsync(biometricVerified: false) }
                    }
                    .disabled(state.isBusy)
                    .buttonStyle(.borderedProminent)
                    .tint(state.activeConnection?.environment.accent ?? t.emerald)
                }
            }
        }
        .padding(20)
        .frame(width: 540)
        .background(t.panel)
        .onDisappear {
            authContext?.invalidate()
            authContext = nil
            authAttemptID = nil
            isAuthenticating = false
        }
    }
}

struct RawSQLSafeModeSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var typedConfirm: String = ""
    @State private var authFeedback: String = ""
    @State private var authContext: LAContext? = nil
    @State private var authAttemptID: UUID? = nil
    @State private var isAuthenticating: Bool = false

    private var t: QryBaseTheme { state.theme }

    private var requiresBiometric: Bool {
        state.pendingRawSafeMode?.action == "require_biometric"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.shield.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(Color(hex: 0xE5484D))
                Text("Safe Mode Blocked Raw SQL Mutation")
                    .font(.headline)
                    .foregroundStyle(t.text)
            }

            if let assess = state.pendingRawSafeMode {
                Text("\(assess.action.uppercased()) · \(assess.safety_class.uppercased()) — \(assess.reason)")
                    .font(.system(size: 12))
                    .foregroundStyle(Color(hex: 0xD97706))
            }

            ScrollView {
                Text(state.pendingRawSQL)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(height: 150)
            .background(t.canvas)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
            .cornerRadius(6)

            if requiresBiometric && !isDeviceAuthAvailable() {
                QBTextInputField(placeholder: "Device authentication unavailable — type CONFIRM to authorize", text: $typedConfirm, icon: "shield", mono: true, theme: t)
            }

            if !authFeedback.isEmpty {
                Text(authFeedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Spacer()
                Button("Cancel") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.showRawSQLSafeModeModal = false
                    state.pendingRawSQL = ""
                    state.pendingRawSafeMode = nil
                }
                if requiresBiometric {
                    let canAuth = isDeviceAuthAvailable()
                    Button(canAuth ? "Authenticate & Execute" : "Execute (Confirmed)") {
                        if canAuth {
                            guard !isAuthenticating else { return }
                            let targetSession = state.sessionHandle
                            let targetSQL = state.pendingRawSQL
                            let attemptID = UUID()
                            authContext?.invalidate()
                            authAttemptID = attemptID
                            isAuthenticating = true
                            authContext = requestBiometricOrDeviceAuth(reason: "Authorize QryBase Guarded Safe Mode SQL execution") { ok, errMsg in
                                guard authAttemptID == attemptID else { return }
                                isAuthenticating = false
                                authContext = nil
                                authAttemptID = nil
                                guard state.showRawSQLSafeModeModal,
                                      state.sessionHandle == targetSession,
                                      state.pendingRawSQL == targetSQL,
                                      !targetSQL.isEmpty else { return }
                                if ok {
                                    authFeedback = ""
                                    Task { await state.confirmPendingRawSQLAsync(biometricVerified: true) }
                                } else {
                                    authFeedback = errMsg ?? "Authentication cancelled."
                                }
                            }
                        } else if typedConfirm.trimmingCharacters(in: .whitespaces) == "CONFIRM" {
                            authFeedback = ""
                            Task { await state.confirmPendingRawSQLAsync(biometricVerified: true) }
                        } else {
                            authFeedback = "Type CONFIRM above to authorize this guarded SQL execution."
                        }
                    }
                    .disabled(isAuthenticating || state.isBusy)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                } else {
                    Button("Approve & Execute") {
                        Task { await state.confirmPendingRawSQLAsync(biometricVerified: false) }
                    }
                    .disabled(state.isBusy)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                }
            }
        }
        .padding(20)
        .frame(width: 520)
        .background(t.panel)
        .onDisappear {
            authContext?.invalidate()
            authContext = nil
            authAttemptID = nil
            isAuthenticating = false
        }
    }
}

struct DeepLinkApprovalSheet: View {
    @ObservedObject var state: QryBaseAppState

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "link.badge.plus")
                    .font(.system(size: 18))
                    .foregroundStyle(t.emerald)
                Text("Approve External QryBase Link")
                    .font(.headline)
                    .foregroundStyle(t.text)
            }

            switch state.pendingDeepLink {
            case .share(let token, let origin):
                Text("An external link wants to open shared snapshot \(token.prefix(12))…")
                    .font(.system(size: 12))
                    .foregroundStyle(t.text)
                if let origin {
                    Text("This link also requests switching your QryBase Cloud server origin to:\n\(origin)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(Color(hex: 0xD97706))
                }
            case .connect(_, let preview):
                Text("An external link wants to add a database connection:")
                    .font(.system(size: 12))
                    .foregroundStyle(t.text)
                Text("\(preview.name) · \(preview.engine.displayName) · \(preview.subtitle)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(t.muted)
            case nil:
                EmptyView()
            }

            HStack {
                Spacer()
                Button("Decline") { state.dismissPendingDeepLink() }
                Button("Approve") { state.approvePendingDeepLink() }
                    .buttonStyle(.borderedProminent)
                    .tint(t.emerald)
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(t.panel)
    }
}

struct InsertRowSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var fieldDrafts: [String: String] = [:]
    @State private var nullColumns: Set<String> = []
    @State private var validationError: String = ""

    private var t: QryBaseTheme { state.theme }

    private var columns: [CoreColumnInfo] {
        state.tableInfo(named: state.activeTable)?.columns ?? []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Stage New Row (+ Row) — \(state.activeTable ?? "")")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Row stages locally in emerald until explicit ⌘S commit. Toggle NULL for explicit SQL NULL or leave blank to use column DEFAULT.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(columns) { col in
                        let isGenerated = col.extra?.uppercased().contains("GENERATED") == true
                        HStack(spacing: 8) {
                            HStack(spacing: 4) {
                                if col.is_primary_key {
                                    Image(systemName: "key.fill")
                                        .font(.system(size: 9))
                                        .foregroundStyle(Color(hex: 0xF59E0B))
                                }
                                Text(col.name)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(isGenerated ? t.muted : t.text)
                            }
                            .frame(width: 130, alignment: .leading)

                            QBTextInputField(
                                placeholder: isGenerated
                                    ? "GENERATED (computed by database)"
                                    : (nullColumns.contains(col.name) ? "NULL" : "\(col.data_type)\(col.nullable ? " (nullable)" : " NOT NULL")"),
                                text: Binding(
                                    get: { fieldDrafts[col.name] ?? "" },
                                    set: {
                                        fieldDrafts[col.name] = $0
                                        if !$0.isEmpty { nullColumns.remove(col.name) }
                                    }
                                ),
                                mono: true,
                                disabled: isGenerated || nullColumns.contains(col.name),
                                theme: t
                            )

                            if col.nullable && !isGenerated {
                                Toggle("NULL", isOn: Binding(
                                    get: { nullColumns.contains(col.name) },
                                    set: { isNull in
                                        if isNull {
                                            nullColumns.insert(col.name)
                                            fieldDrafts[col.name] = ""
                                        } else {
                                            nullColumns.remove(col.name)
                                        }
                                    }
                                ))
                                .toggleStyle(.checkbox)
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(t.muted)
                            }
                        }
                    }
                }
            }
            .frame(maxHeight: 260)

            if !validationError.isEmpty {
                Text(validationError)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Spacer()
                Button("Cancel") { state.showInsertRowModal = false }
                Button("Stage Row") {
                    var values: [String: String?] = [:]
                    for col in columns {
                        if col.extra?.uppercased().contains("GENERATED") == true {
                            continue
                        }
                        if nullColumns.contains(col.name) {
                            values.updateValue(nil, forKey: col.name)
                            continue
                        }
                        let raw = fieldDrafts[col.name] ?? ""
                        if !raw.isEmpty {
                            values.updateValue(raw, forKey: col.name)
                        }
                    }
                    guard !values.isEmpty else {
                        validationError = "Enter at least one column value or mark a column NULL to stage a row."
                        return
                    }
                    validationError = ""
                    state.stageNewRow(values: values)
                    state.showInsertRowModal = false
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 520)
        .background(t.panel)
    }
}

struct OpenDatabaseSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""
    @State private var selectedDB: String? = nil
    @FocusState private var searchFocused: Bool

    private var t: QryBaseTheme { state.theme }
    private var envAccent: Color { state.activeConnection?.environment.accent ?? Color(hex: 0xE5484D) }
    private var canCreateDatabase: Bool {
        state.activeConnection?.engine.supportsCreateDatabase == true && state.activeConnection?.readOnly != true
    }

    private var filteredDatabases: [String] {
        let all = state.databases
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return all }
        return all.filter { $0.localizedCaseInsensitiveContains(q) }
    }

    private func openSelected() {
        guard let db = selectedDB ?? filteredDatabases.first else { return }
        state.showOpenDatabaseModal = false
        if db != state.activeDatabase {
            Task { await state.switchDatabaseAsync(db) }
        }
    }

    private func moveSelection(by delta: Int) {
        let items = filteredDatabases
        guard !items.isEmpty else { return }
        if let cur = selectedDB, let idx = items.firstIndex(of: cur) {
            let next = max(0, min(items.count - 1, idx + delta))
            selectedDB = items[next]
        } else {
            selectedDB = items.first
        }
    }

    var body: some View {
        VStack(spacing: 12) {
            ZStack {
                Text("Open database")
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(t.text)
                if state.isLoadingDatabases {
                    HStack {
                        Spacer()
                        ProgressView()
                            .controlSize(.mini)
                    }
                }
            }
            .frame(maxWidth: .infinity)

            // Rounded search field with environment-accent focus ring (Image 3)
            HStack(spacing: 7) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
                TextField("Search for database...", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .focused($searchFocused)
                    .onSubmit { openSelected() }
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(t.canvas)
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .stroke(searchFocused ? envAccent.opacity(0.85) : t.border, lineWidth: searchFocused ? 1.5 : 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

            // Clean borderless scrollable list (no heavy horizontal separators)
            ScrollView {
                LazyVStack(spacing: 2) {
                    if state.isLoadingDatabases && filteredDatabases.isEmpty {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Loading databases…")
                                .font(.system(size: 12))
                                .foregroundStyle(t.muted)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 48)
                    } else if filteredDatabases.isEmpty {
                        Text("No matching databases")
                            .font(.system(size: 12))
                            .foregroundStyle(t.muted)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 48)
                    } else {
                        ForEach(filteredDatabases, id: \.self) { db in
                            let isSelected = (selectedDB == db)
                            let isActive = (db == state.activeDatabase)
                            HStack(spacing: 9) {
                                Image(systemName: "cylinder.fill")
                                    .font(.system(size: 13.5))
                                    .foregroundStyle(Color(hex: 0x5B9BD5))
                                Text(db)
                                    .font(.system(size: 13, weight: isSelected ? .medium : .regular))
                                    .foregroundStyle(t.text)
                                    .lineLimit(1)
                                Spacer()
                                if isActive {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 10.5, weight: .semibold))
                                        .foregroundStyle(t.muted)
                                }
                            }
                            .padding(.horizontal, 10)
                            .frame(height: 28)
                            .background(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .fill(isSelected ? t.hover : Color.clear)
                            )
                            .contentShape(Rectangle())
                            .onTapGesture(count: 2) {
                                selectedDB = db
                                openSelected()
                            }
                            .onTapGesture(count: 1) {
                                selectedDB = db
                            }
                        }
                    }
                }
                .padding(.vertical, 2)
            }
            .frame(height: 280)

            // Bottom Footer: Cancel | New... | Open (Image 3)
            HStack(spacing: 8) {
                Button("Cancel") {
                    state.showOpenDatabaseModal = false
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.text)
                .frame(minWidth: 74, minHeight: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .keyboardShortcut(.cancelAction)

                Spacer()

                Button("New...") {
                    state.showOpenDatabaseModal = false
                    state.showNewDatabaseModal = true
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(canCreateDatabase ? t.text : t.muted)
                .frame(minWidth: 74, minHeight: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .disabled(!canCreateDatabase)
                .help(canCreateDatabase ? "Create a new database on this server" : "Database creation is supported on writable PostgreSQL / MySQL servers")

                Button("Open") {
                    openSelected()
                }
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.white)
                .frame(minWidth: 74, minHeight: 28)
                .background(envAccent)
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .disabled(selectedDB == nil && filteredDatabases.isEmpty)
                .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 4)
        }
        .padding(16)
        .frame(width: 376)
        .background(t.panel)
        .onAppear {
            selectedDB = state.databases.contains(state.activeDatabase)
                ? state.activeDatabase
                : state.databases.first
            searchFocused = true
            Task {
                await state.loadDatabasesAsync()
                if selectedDB == nil || !state.databases.contains(selectedDB ?? "") {
                    selectedDB = state.databases.contains(state.activeDatabase)
                        ? state.activeDatabase
                        : state.databases.first
                }
            }
        }
        .onChange(of: query) { _, _ in
            if let cur = selectedDB, !filteredDatabases.contains(cur) {
                selectedDB = filteredDatabases.first
            } else if selectedDB == nil {
                selectedDB = filteredDatabases.first
            }
        }
        .onKeyPress(.downArrow) {
            moveSelection(by: 1)
            return .handled
        }
        .onKeyPress(.upArrow) {
            moveSelection(by: -1)
            return .handled
        }
    }
}

struct NewDatabaseSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var dbName: String = ""
    @State private var encoding: String = "Default"
    @State private var collation: String = "Default"
    @State private var errorMessage: String = ""
    @State private var isCreating: Bool = false
    @FocusState private var nameFocused: Bool

    private var t: QryBaseTheme { state.theme }
    private var envAccent: Color { state.activeConnection?.environment.accent ?? Color(hex: 0xE5484D) }
    private var isMysqlFamily: Bool { state.activeConnection?.engine.driverFamily == .mysql }

    private var encodingOptions: [String] {
        if isMysqlFamily {
            return ["Default", "utf8mb4", "utf8mb3", "latin1", "ascii"]
        }
        return ["Default", "UTF8", "LATIN1", "SQL_ASCII"]
    }

    private var collationOptions: [String] {
        if isMysqlFamily {
            return ["Default", "utf8mb4_0900_ai_ci", "utf8mb4_unicode_ci", "utf8mb4_general_ci", "latin1_swedish_ci"]
        }
        return ["Default", "en_US.UTF-8", "C.UTF-8", "C", "POSIX"]
    }

    private func createAndReturn() {
        guard !isCreating else { return }
        let trimmed = dbName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            errorMessage = "Enter a database name."
            return
        }
        let enc = encoding == "Default" ? "" : encoding
        let col = collation == "Default" ? "" : collation
        isCreating = true
        errorMessage = ""
        Task {
            do {
                try await state.createDatabaseAsync(name: trimmed, encoding: enc, collation: col)
                isCreating = false
                state.showNewDatabaseModal = false
                state.showOpenDatabaseModal = true
            } catch {
                isCreating = false
                errorMessage = error.localizedDescription
            }
        }
    }

    var body: some View {
        VStack(spacing: 14) {
            Text("New Database")
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(t.text)
                .frame(maxWidth: .infinity, alignment: .center)

            VStack(spacing: 10) {
                HStack(spacing: 10) {
                    Text("Name:")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                        .frame(width: 72, alignment: .trailing)
                    TextField("", text: $dbName)
                        .textFieldStyle(.plain)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .focused($nameFocused)
                        .padding(.horizontal, 10)
                        .frame(height: 28)
                        .background(t.canvas)
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .stroke(nameFocused ? envAccent.opacity(0.85) : t.border, lineWidth: nameFocused ? 1.5 : 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                        .onSubmit { createAndReturn() }
                }

                HStack(spacing: 10) {
                    Text("Encoding:")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                        .frame(width: 72, alignment: .trailing)
                    QBSelectMenu(title: encoding, theme: t, height: 30) {
                        ForEach(encodingOptions, id: \.self) { opt in
                            Button(opt) { encoding = opt }
                        }
                    }
                }

                HStack(spacing: 10) {
                    Text("Collation:")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                        .frame(width: 72, alignment: .trailing)
                    QBSelectMenu(title: collation, theme: t, height: 30) {
                        ForEach(collationOptions, id: \.self) { opt in
                            Button(opt) { collation = opt }
                        }
                    }
                }
            }

            if !errorMessage.isEmpty {
                Text(errorMessage)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            HStack(spacing: 8) {
                if isCreating {
                    HStack(spacing: 5) {
                        ProgressView().controlSize(.mini)
                        Text("Creating…")
                            .font(.system(size: 11.5))
                            .foregroundStyle(t.muted)
                    }
                }
                Spacer()
                Button("Cancel") {
                    state.showNewDatabaseModal = false
                    state.showOpenDatabaseModal = true
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.text)
                .frame(minWidth: 74, minHeight: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .disabled(isCreating)
                .keyboardShortcut(.cancelAction)

                Button(isCreating ? "Creating…" : "OK") {
                    createAndReturn()
                }
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.white)
                .frame(minWidth: 74, minHeight: 28)
                .background(envAccent)
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .disabled(isCreating || dbName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 4)
        }
        .padding(18)
        .frame(width: 376)
        .background(t.panel)
        .onAppear { nameFocused = true }
    }
}

/// 2-Step Engine Picker shown first when creating a new connection (Image 6).
struct ChooseConnectionEngineSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""
    @State private var selectedEngine: ConnectionEngine = .postgres
    @FocusState private var searchFocused: Bool

    private var t: QryBaseTheme { state.theme }
    private let accent = Color(hex: 0xE5484D)

    private var filteredEngines: [ConnectionEngine] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return ConnectionEngine.allCases }
        return ConnectionEngine.allCases.filter {
            $0.displayName.localizedCaseInsensitiveContains(q)
                || $0.badge.localizedCaseInsensitiveContains(q)
        }
    }

    private let columns = Array(repeating: GridItem(.flexible(), spacing: 8), count: 6)

    private func proceedWithSelectedEngine() {
        state.editingConnection = nil
        state.pendingNewConnectionEngine = selectedEngine
        state.showEnginePickerModal = false
        state.showCreateConnectionModal = true
    }

    var body: some View {
        VStack(spacing: 14) {
            // Rounded search field with focus ring (Image 6)
            HStack(spacing: 7) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
                TextField("Search", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .focused($searchFocused)
                    .onSubmit { proceedWithSelectedEngine() }
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(t.canvas)
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .stroke(searchFocused ? accent.opacity(0.85) : t.border, lineWidth: searchFocused ? 1.5 : 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

            // 6-column circular-badge grid of all 23 engines (all 4 rows fit cleanly with zero clipping)
            ScrollView {
                LazyVGrid(columns: columns, spacing: 6) {
                    ForEach(filteredEngines, id: \.self) { item in
                        let isSelected = (item == selectedEngine)
                        VStack(spacing: 5) {
                            ZStack {
                                Circle()
                                    .fill(Color(hex: item.colorHex))
                                    .frame(width: 40, height: 40)
                                    .overlay(
                                        Circle()
                                            .stroke(
                                                item == .duckdb ? t.border : Color.clear,
                                                lineWidth: 1
                                            )
                                    )
                                Text(item.badge)
                                    .font(.system(size: 15, weight: .bold))
                                    .foregroundStyle(.white)
                            }
                            Text(item.displayName)
                                .font(.system(size: 11, weight: isSelected ? .medium : .regular))
                                .foregroundStyle(t.text)
                                .multilineTextAlignment(.center)
                                .lineLimit(2)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(minHeight: 27, alignment: .top)
                        }
                        .padding(.horizontal, 4)
                        .padding(.vertical, 6)
                        .frame(maxWidth: .infinity)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(isSelected ? t.hover.opacity(0.55) : Color.clear)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .stroke(isSelected ? accent : Color.clear, lineWidth: 1.5)
                        )
                        .contentShape(Rectangle())
                        .onTapGesture(count: 2) {
                            selectedEngine = item
                            proceedWithSelectedEngine()
                        }
                        .onTapGesture(count: 1) {
                            selectedEngine = item
                        }
                    }
                }
                .padding(.vertical, 2)
                .padding(.horizontal, 2)
            }
            .frame(height: 392)

            // Bottom Footer: Cancel | Import Connection | New Group | Create (Image 6)
            HStack(spacing: 8) {
                Button("Cancel") {
                    state.showEnginePickerModal = false
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.text)
                .padding(.horizontal, 14)
                .frame(height: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .keyboardShortcut(.cancelAction)

                Spacer()

                Button("Import Connection") {
                    state.showEnginePickerModal = false
                    state.showImportModal = true
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.text)
                .padding(.horizontal, 12)
                .frame(height: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)

                Button("New Group") {
                    state.showEnginePickerModal = false
                    state.showNewGroupModal = true
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.text)
                .padding(.horizontal, 12)
                .frame(height: 28)
                .background(t.hover)
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(t.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)

                Button("Create") {
                    proceedWithSelectedEngine()
                }
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 16)
                .frame(height: 28)
                .background(accent)
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(width: 580)
        .background(t.panel)
        .onAppear {
            selectedEngine = state.pendingNewConnectionEngine
            searchFocused = true
        }
        .onChange(of: query) { _, _ in
            if !filteredEngines.contains(selectedEngine), let first = filteredEngines.first {
                selectedEngine = first
            }
        }
    }
}

struct NewConnectionGroupSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var groupName: String = ""
    @FocusState private var fieldFocused: Bool

    private var t: QryBaseTheme { state.theme }

    private func submit() {
        let trimmed = groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        state.addConnectionGroup(trimmed)
        state.showNewGroupModal = false
    }

    var body: some View {
        VStack(spacing: 14) {
            HStack {
                Text("New Connection Group")
                    .font(.system(size: 14.5, weight: .semibold))
                    .foregroundStyle(t.text)
                Spacer()
                QBModalCloseButton(theme: t) { state.showNewGroupModal = false }
            }

            HStack(spacing: 10) {
                Text("Name")
                    .font(.system(size: 12.5))
                    .foregroundStyle(t.muted)
                TextField("e.g. Production AWS", text: $groupName)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .focused($fieldFocused)
                    .padding(.horizontal, 10)
                    .frame(height: 32)
                    .background(t.canvas)
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .stroke(fieldFocused ? QryBasePalette.brandEmerald.opacity(0.85) : t.border, lineWidth: fieldFocused ? 1.5 : 1)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .onSubmit { submit() }
            }

            HStack(spacing: 8) {
                Spacer()
                Button("Cancel") { state.showNewGroupModal = false }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .keyboardShortcut(.cancelAction)
                Button("Create Group") { submit() }
                    .buttonStyle(QBPrimaryEmeraldButtonStyle())
                    .disabled(groupName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(18)
        .frame(width: 360)
        .background(t.panel)
        .tint(QryBasePalette.brandEmerald)
        .onAppear { fieldFocused = true }
    }
}

struct OpenAnythingSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""
    @FocusState private var searchFocused: Bool

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        let tables = (state.schema?.tables ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
        let views = (state.schema?.views ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(t.muted)
                TextField("Jump to table, view, or SQL editor…", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14.5))
                    .foregroundStyle(t.text)
                    .focused($searchFocused)
                Text("ESC")
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 3)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 5))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 13)
            .background(t.toolbar)
            .overlay(Rectangle().frame(height: 1).foregroundStyle(t.border), alignment: .bottom)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    Button {
                        state.openSqlTab()
                        state.showOpenAnythingModal = false
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "terminal")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                                .frame(width: 24, height: 24)
                                .background(QryBasePalette.brandEmerald.opacity(0.14))
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                            Text("New SQL Query Tab")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(t.text)
                            Spacer()
                            Text("⌘E")
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .foregroundStyle(t.muted)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .focusEffectDisabled()

                    if !tables.isEmpty {
                        Text("TABLES")
                            .font(.system(size: 10, weight: .semibold))
                            .tracking(0.5)
                            .foregroundStyle(t.muted)
                            .padding(.horizontal, 10)
                            .padding(.top, 8)
                            .padding(.bottom, 2)
                        ForEach(tables) { tbl in
                            Button {
                                state.showOpenAnythingModal = false
                                Task { await state.openTableTabAsync(tbl.name, schema: tbl.schema) }
                            } label: {
                                HStack(spacing: 9) {
                                    Image(systemName: "tablecells")
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(QryBasePalette.brandEmerald)
                                    Text(tbl.name)
                                        .font(.system(size: 12.5, design: .monospaced))
                                        .foregroundStyle(t.text)
                                    Spacer()
                                    Text("\(tbl.columns.count) cols")
                                        .font(.system(size: 11))
                                        .foregroundStyle(t.muted)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .focusEffectDisabled()
                        }
                    }

                    if !views.isEmpty {
                        Text("VIEWS")
                            .font(.system(size: 10, weight: .semibold))
                            .tracking(0.5)
                            .foregroundStyle(t.muted)
                            .padding(.horizontal, 10)
                            .padding(.top, 8)
                            .padding(.bottom, 2)
                        ForEach(views) { v in
                            Button {
                                state.showOpenAnythingModal = false
                                Task { await state.openTableTabAsync(v.name, schema: v.schema) }
                            } label: {
                                HStack(spacing: 9) {
                                    Image(systemName: "eye")
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(t.muted)
                                    Text(v.name)
                                        .font(.system(size: 12.5, design: .monospaced))
                                        .foregroundStyle(t.text)
                                    Spacer()
                                    Text("VIEW")
                                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                        .foregroundStyle(t.muted)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .focusEffectDisabled()
                        }
                    }
                }
                .padding(8)
            }
            .frame(maxHeight: 310)
        }
        .frame(width: 500)
        .background(t.panel)
        .tint(QryBasePalette.brandEmerald)
        .onAppear { searchFocused = true }
        .onExitCommand { state.showOpenAnythingModal = false }
    }
}

private enum ConnectionSettingsSection: String, CaseIterable, Identifiable {
    case general = "General"
    case sshProxies = "SSH & Proxies"
    case sslTls = "SSL/TLS"
    case appearance = "Appearance"
    case safeMode = "Safe Mode"
    case aiMcp = "AI & MCP"
    case startup = "Startup & Scripts"
    case advanced = "Advanced"

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .general: return "gearshape"
        case .sshProxies: return "globe"
        case .sslTls: return "lock.shield"
        case .appearance: return "paintpalette"
        case .safeMode: return "shield"
        case .aiMcp: return "sparkles"
        case .startup: return "terminal"
        case .advanced: return "slider.horizontal.3"
        }
    }
}

private enum ConnectionAddressMode: String, CaseIterable {
    case hostAndPort = "Host and Port"
    case connectionURL = "Connection URL"
}

struct CreateConnectionSheet: View {
    @ObservedObject var state: QryBaseAppState

    @State private var selectedSection: ConnectionSettingsSection = .general
    @State private var connectionID: String = UUID().uuidString
    @State private var engine: ConnectionEngine = .postgres
    @State private var name: String = "Local PostgreSQL"
    @State private var env: ConnectionEnvironment = .local
    @State private var syncScope: String = "personal"
    @State private var syncVersion: Int64 = 0
    @State private var syncSecretVersion: Int64 = 0

    // Connection
    @State private var addressMode: ConnectionAddressMode = .hostAndPort
    @State private var connectionURLInput: String = ""
    @State private var host: String = "127.0.0.1"
    @State private var port: String = "5432"
    @State private var database: String = "postgres"
    @State private var sqliteInMemory: Bool = false
    @State private var sqlitePath: String = ":memory:"

    // Authentication
    @State private var promptPasswordOnConnect: Bool = false
    @State private var saslMechanism: String = "none"
    @State private var user: String = "postgres"
    @State private var savePasswordInKeychain: Bool = true
    @State private var password: String = ""
    @State private var showPassword: Bool = false

    // SSL/TLS
    @State private var tlsMode: String = "prefer"
    @State private var tlsCaPath: String = ""

    // SSH & Proxies
    @State private var sshEnabled: Bool = false
    @State private var sshHost: String = ""
    @State private var sshPort: String = "22"
    @State private var sshUser: String = ""
    @State private var sshKeyPath: String = ""

    // Safe Mode, AI & MCP, Startup, Advanced
    @State private var safeMode: String = "off"
    @State private var userCustomizedSafeMode: Bool = false
    @State private var readOnly: Bool = false
    @State private var allowAiSchema: Bool = true
    @State private var allowMcpReadOnly: Bool = true
    @State private var startupSql: String = ""
    @State private var preConnectScript: String = ""
    @State private var postDisconnectScript: String = ""
    @State private var preConnectTimeoutSeconds: Int = 30
    @State private var connectTimeoutSeconds: Int = 10

    // Test status
    @State private var isTesting: Bool = false
    @State private var testFeedback: String = ""
    @State private var testFailed: Bool = false
    @State private var testTask: Task<Void, Never>? = nil
    @State private var didLoadInitialState: Bool = false

    private var t: QryBaseTheme { state.theme }
    private var isEditing: Bool { state.editingConnection != nil }

    private var headerTitle: String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "New Connection" : trimmed
    }

    private var tlsModeDisplay: String {
        switch tlsMode {
        case "prefer": return "Prefer"
        case "require": return "Require"
        case "verify_ca": return "Verify CA"
        case "verify_full": return "Verify Full"
        case "disable": return "Disable"
        default: return tlsMode
        }
    }

    private var safeModeDisplay: String {
        switch safeMode {
        case "off": return "Off"
        case "alert": return "Alert"
        case "guarded": return "Guarded"
        default: return safeMode.capitalized
        }
    }

    private var environmentDisplay: String {
        switch env {
        case .production: return "Production"
        case .staging: return "Staging"
        case .local: return "Local"
        }
    }

    private func loadInitialStateIfNeeded() {
        guard !didLoadInitialState else { return }
        didLoadInitialState = true
        if let existing = state.editingConnection {
            connectionID = existing.id
            engine = existing.engine
            name = existing.name
            env = existing.environment
            host = existing.host
            port = String(existing.port == 0 ? existing.engine.defaultPort : existing.port)
            database = existing.database
            let path = existing.sqlitePath ?? ":memory:"
            sqlitePath = path
            sqliteInMemory = (path == ":memory:")
            user = existing.username
            savePasswordInKeychain = existing.savePasswordInKeychain
            promptPasswordOnConnect = existing.promptPasswordOnConnect
            if existing.savePasswordInKeychain && !existing.promptPasswordOnConnect {
                password = state.loadKeychainPassword(for: existing.id)
            } else {
                password = ""
            }
            tlsMode = existing.tlsMode
            tlsCaPath = existing.tlsCaPath ?? ""
            saslMechanism = existing.saslMechanism
            sshEnabled = existing.sshEnabled
            sshHost = existing.sshHost
            sshPort = String(existing.sshPort)
            sshUser = existing.sshUser
            sshKeyPath = existing.sshKeyPath
            safeMode = existing.safeMode
            userCustomizedSafeMode = true
            readOnly = existing.readOnly
            allowAiSchema = existing.allowAiSchema
            allowMcpReadOnly = existing.allowMcpReadOnly
            startupSql = existing.startupSql
            preConnectScript = existing.preConnectScript
            postDisconnectScript = existing.postDisconnectScript
            preConnectTimeoutSeconds = existing.preConnectTimeoutSeconds
            connectTimeoutSeconds = existing.connectTimeoutSeconds
            syncScope = existing.syncScope
            syncVersion = existing.syncVersion
            syncSecretVersion = existing.syncSecretVersion
        } else {
            let chosen = state.pendingNewConnectionEngine
            engine = chosen
            name = chosen.displayName
            host = "127.0.0.1"
            port = chosen.defaultPort == 0 ? "" : String(chosen.defaultPort)
            user = chosen.defaultUsername
            database = chosen.defaultDatabase
            tlsMode = chosen.defaultTlsMode
            saslMechanism = "none"
            sqlitePath = ":memory:"
            sqliteInMemory = false
        }
    }

    private func switchEngine(to next: ConnectionEngine) {
        let prev = engine
        engine = next
        guard prev != next else { return }
        port = next.defaultPort == 0 ? "" : String(next.defaultPort)
        tlsMode = next.defaultTlsMode
        user = next.defaultUsername
        database = next.defaultDatabase
        if next.isFileBased && sqlitePath.isEmpty {
            sqlitePath = ":memory:"
            sqliteInMemory = true
        }
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedName.isEmpty || trimmedName == prev.displayName || trimmedName.hasPrefix("Local ") {
            name = next.displayName
        }
        testFeedback = ""
        testFailed = false
    }

    private func buildItem() -> SavedConnectionItem {
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedUser = user.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedDB = database.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSQLite = sqliteInMemory ? ":memory:" : sqlitePath.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedPort = UInt16(port.trimmingCharacters(in: .whitespacesAndNewlines)) ?? engine.defaultPort
        let resolvedSQLitePath = trimmedSQLite.isEmpty ? ":memory:" : trimmedSQLite
        let resolvedDB: String
        switch engine.driverFamily {
        case .redis:
            resolvedDB = trimmedDB.isEmpty ? "db0" : trimmedDB
        case .kafka:
            resolvedDB = trimmedDB.isEmpty ? "kafka" : trimmedDB
        case .sqlite:
            resolvedDB = resolvedSQLitePath == ":memory:"
                ? "main"
                : URL(fileURLWithPath: resolvedSQLitePath).deletingPathExtension().lastPathComponent
        case .mysql:
            resolvedDB = trimmedDB
        case .postgres, .pluginPending:
            resolvedDB = trimmedDB.isEmpty ? engine.defaultDatabase : trimmedDB
        }
        let resolvedHost = trimmedHost.isEmpty ? "127.0.0.1" : trimmedHost
        let subtitle: String
        if engine.isFileBased {
            subtitle = resolvedSQLitePath
        } else if engine.driverFamily == .redis {
            subtitle = "\(resolvedHost):\(resolvedPort) (\(resolvedDB))"
        } else if engine.driverFamily == .kafka {
            let mechTag = saslMechanism == "none" ? "" : " · \(saslMechanism)"
            subtitle = "\(resolvedHost):\(resolvedPort)\(mechTag)"
        } else if resolvedDB.isEmpty {
            subtitle = "\(resolvedHost):\(resolvedPort)"
        } else {
            subtitle = "\(resolvedHost):\(resolvedPort) : \(resolvedDB)"
        }
        let trimmedCA = tlsCaPath.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedSshPort = UInt16(sshPort.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 22
        return SavedConnectionItem(
            id: connectionID,
            name: name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? engine.displayName
                : name.trimmingCharacters(in: .whitespacesAndNewlines),
            engine: engine,
            environment: env,
            subtitle: subtitle,
            host: resolvedHost,
            port: resolvedPort,
            username: trimmedUser,
            database: resolvedDB,
            sqlitePath: engine.isFileBased ? resolvedSQLitePath : nil,
            safeMode: safeMode,
            tlsMode: engine.isFileBased ? "disable" : tlsMode,
            tlsCaPath: (engine.isFileBased || trimmedCA.isEmpty) ? nil : trimmedCA,
            saslMechanism: engine == .kafka ? saslMechanism : "none",
            savePasswordInKeychain: savePasswordInKeychain,
            promptPasswordOnConnect: promptPasswordOnConnect,
            readOnly: readOnly,
            startupSql: startupSql,
            preConnectScript: preConnectScript,
            postDisconnectScript: postDisconnectScript,
            preConnectTimeoutSeconds: preConnectTimeoutSeconds,
            allowAiSchema: allowAiSchema,
            allowMcpReadOnly: allowMcpReadOnly,
            connectTimeoutSeconds: connectTimeoutSeconds,
            sshEnabled: sshEnabled,
            sshHost: sshHost.trimmingCharacters(in: .whitespacesAndNewlines),
            sshPort: resolvedSshPort,
            sshUser: sshUser.trimmingCharacters(in: .whitespacesAndNewlines),
            sshKeyPath: sshKeyPath.trimmingCharacters(in: .whitespacesAndNewlines),
            syncScope: syncScope,
            syncScopeLabel: state.syncVaultDisplayLabel(for: syncScope),
            syncVersion: syncVersion,
            syncSecretVersion: syncSecretVersion
        )
    }

    private func applyConnectionURL(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            testFeedback = "Enter a connection URL first."
            testFailed = true
            return
        }
        do {
            let parsed = try QryBaseCore.importConnectionURL(trimmed, name: name)
            switch parsed.engine.lowercased() {
            case "postgres", "postgresql": engine = .postgres
            case "redshift": engine = .redshift
            case "cockroach", "cockroachdb": engine = .cockroach
            case "greenplum": engine = .greenplum
            case "mysql": engine = .mysql
            case "mariadb", "singlestore": engine = .mariadb
            case "redis", "valkey": engine = .redis
            case "kafka", "redpanda": engine = .kafka
            case "sqlite", "sqlite3": engine = .sqlite
            case "libsql": engine = .libsql
            default:
                testFeedback = "Unsupported engine in URL: \(parsed.engine)"
                testFailed = true
                return
            }
            if !parsed.name.isEmpty && (name.isEmpty || name == "Local PostgreSQL" || name == "Local SQLite" || name == "Local Redis") {
                name = parsed.name
            }
            host = parsed.host.isEmpty ? "127.0.0.1" : parsed.host
            port = String(parsed.port == 0 ? engine.defaultPort : parsed.port)
            if let u = parsed.username { user = u }
            if let db = parsed.database { database = db }
            if let fp = parsed.file_path {
                sqlitePath = fp
                sqliteInMemory = (fp == ":memory:")
            }
            if let tls = parsed.tls_mode { tlsMode = tls }
            if let ca = parsed.tls_ca_path { tlsCaPath = ca }
            if let ro = parsed.read_only { readOnly = ro }
            if let comps = URLComponents(string: trimmed), let pw = comps.password, !pw.isEmpty {
                password = pw
                promptPasswordOnConnect = false
            }
            addressMode = .hostAndPort
            testFeedback = "Parsed URL into connection fields."
            testFailed = false
        } catch {
            testFeedback = error.localizedDescription
            testFailed = true
        }
    }

    private func pickAndImportKafkaConfig(format: String, title: String) {
        let panel = NSOpenPanel()
        panel.title = title
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let raw = try String(contentsOf: url, encoding: .utf8)
                applyImportedKafkaConfig(raw, format: format)
            } catch {
                testFeedback = "Unable to read file: \(error.localizedDescription)"
                testFailed = true
            }
        }
    }

    private func applyImportedKafkaConfig(_ raw: String, format: String) {
        do {
            let imported = try QryBaseCore.importKafkaConfig(raw, format: format, defaultName: name)
            guard let first = imported.first else {
                testFeedback = "No Kafka broker entries found in config."
                testFailed = true
                return
            }
            engine = .kafka
            addressMode = .hostAndPort
            if !first.config.name.isEmpty {
                name = first.config.name
            }
            host = first.config.host
            port = String(first.config.port == 0 ? 9092 : first.config.port)
            database = first.config.database ?? "kafka"
            user = first.config.username ?? ""
            saslMechanism = first.sasl_mechanism
            if let tls = first.config.tls_mode { tlsMode = tls }
            if let ca = first.config.tls_ca_path { tlsCaPath = ca }
            if let parsedEnv = ConnectionEnvironment(rawValue: first.config.environment.lowercased()) {
                env = parsedEnv
            }
            if let sm = first.config.safe_mode {
                safeMode = sm
                userCustomizedSafeMode = true
            }
            let srcLabel: String
            switch first.source_format {
            case "redpanda": srcLabel = "Redpanda"
            case "lenses": srcLabel = "Lenses.io"
            default: srcLabel = "Kafka properties"
            }
            let multiNote = imported.count > 1 ? " (loaded 1 of \(imported.count) profiles)" : ""
            let pwNote = first.had_password ? " — enter SASL password below." : "."
            testFeedback = "Imported \(srcLabel) config\(multiNote)\(pwNote)"
            testFailed = false
        } catch {
            testFeedback = error.localizedDescription
            testFailed = true
        }
    }

    private func resetToDefaults() {
        port = String(engine.defaultPort)
        tlsMode = engine.defaultTlsMode
        tlsCaPath = ""
        saslMechanism = "none"
        safeMode = env == .production ? "guarded" : (env == .staging ? "alert" : "off")
        userCustomizedSafeMode = false
        readOnly = false
        allowAiSchema = true
        allowMcpReadOnly = true
        startupSql = ""
        connectTimeoutSeconds = 10
        sshEnabled = false
        sshHost = ""
        sshPort = "22"
        sshUser = ""
        sshKeyPath = ""
        testFeedback = ""
        testFailed = false
    }

    private func runConnectionTest() {
        testTask?.cancel()
        if addressMode == .connectionURL && !connectionURLInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            applyConnectionURL(connectionURLInput)
            if testFailed { return }
        }
        let item = buildItem()
        let pw = promptPasswordOnConnect ? "" : password
        isTesting = true
        testFailed = false
        testFeedback = ""
        testTask = Task {
            let result = await state.testConnectionAsync(item, password: pw)
            guard !Task.isCancelled else { return }
            isTesting = false
            switch result {
            case .success(let msg):
                testFeedback = msg
                testFailed = false
            case .failure(let err):
                testFeedback = err.localizedDescription
                testFailed = true
            }
        }
    }

    private func saveConnection(connectImmediately: Bool) {
        if addressMode == .connectionURL && !connectionURLInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            applyConnectionURL(connectionURLInput)
            if testFailed { return }
        }
        let conn = buildItem()
        let pw = promptPasswordOnConnect ? "" : password
        let wasEditing = isEditing
        state.addConnection(conn, password: pw)
        if state.activeConnection?.id == conn.id {
            state.activeConnection = conn
        }
        state.editingConnection = nil
        state.showCreateConnectionModal = false
        if connectImmediately {
            Task { await state.openConnectionAsync(conn, password: pw) }
        } else {
            state.setStatus(wasEditing ? "Updated connection \"\(conn.name)\"" : "Saved connection \"\(conn.name)\" — double-click or click Connect to open")
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            // Main 2-Pane Split (Left recessed sidebar card + Right grouped settings cards)
            HStack(alignment: .top, spacing: 16) {
                sidebarPane
                detailPane
            }
            .padding(.horizontal, 14)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(t.canvas)

            // Inline test status strip when active or reported
            if isTesting || !testFeedback.isEmpty {
                Rectangle().fill(t.border).frame(height: 1)
                testFeedbackBanner
            }

            Rectangle().fill(t.border).frame(height: 1)

            // Bottom Action Footer
            footerBar
        }
        .frame(width: 740, height: 570)
        .background(t.canvas)
        .onAppear { loadInitialStateIfNeeded() }
        .onDisappear { testTask?.cancel() }
    }

    // MARK: - Left Recessed Sidebar Card
    private var sidebarPane: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(ConnectionSettingsSection.allCases) { section in
                let isSelected = (selectedSection == section)
                Button {
                    selectedSection = section
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: section.icon)
                            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? env.accent : t.text.opacity(0.88))
                            .frame(width: 18, alignment: .center)
                        Text(section.rawValue)
                            .font(.system(size: 13, weight: isSelected ? .medium : .regular))
                            .foregroundStyle(isSelected ? env.accent : t.text)
                        Spacer()
                        if section == .sslTls && engine != .sqlite && tlsMode != "disable" {
                            Circle()
                                .fill(t.emerald)
                                .frame(width: 6, height: 6)
                        } else if section == .safeMode && readOnly {
                            Text("RO")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .foregroundStyle(env.accent)
                        } else if section == .startup && (!preConnectScript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !postDisconnectScript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) {
                            Circle()
                                .fill(t.emerald)
                                .frame(width: 6, height: 6)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(isSelected ? env.accent.opacity(t.isDark ? 0.16 : 0.13) : Color.clear)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Spacer()
        }
        .padding(8)
        .frame(width: 196)
        .frame(maxHeight: .infinity)
        .background(t.rail)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    // MARK: - Right Scrollable Grouped Form Pane
    private var detailPane: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Live Connection Header
            VStack(alignment: .leading, spacing: 2) {
                Text(headerTitle)
                    .font(.system(size: 15, weight: .bold))
                    .foregroundStyle(t.text)
                    .lineLimit(1)
                Text(engine.displayName)
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
            }
            .padding(.top, 2)
            .padding(.bottom, 14)
            .padding(.horizontal, 2)

            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    switch selectedSection {
                    case .general:
                        generalTabContent
                    case .sshProxies:
                        sshProxiesTabContent
                    case .sslTls:
                        sslTlsTabContent
                    case .appearance:
                        appearanceTabContent
                    case .safeMode:
                        safeModeTabContent
                    case .aiMcp:
                        aiMcpTabContent
                    case .startup:
                        startupTabContent
                    case .advanced:
                        advancedTabContent
                    }
                }
                .padding(.bottom, 10)
                .padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    // MARK: - Tab 1: General
    @ViewBuilder
    private var generalTabContent: some View {
        // Identity Card
        settingsCard {
            settingsRow("Name") {
                TextField("Connection Name", text: $name)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity)
            }
            settingsDivider
            settingsRow("Type") {
                HStack(spacing: 8) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(Color(hex: engine.colorHex))
                            .frame(width: 22, height: 22)
                        Text(engine.badge)
                            .font(.system(size: 10.5, weight: .bold))
                            .foregroundStyle(.white)
                    }
                    Text(engine.displayName)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                    Menu {
                        ForEach(ConnectionEngine.allCases, id: \.self) { candidate in
                            Button {
                                switchEngine(to: candidate)
                            } label: {
                                HStack {
                                    Text(candidate.displayName)
                                    if candidate == engine { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        Text("Change...")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(t.text)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 4)
                            .background(t.hover)
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .stroke(t.border, lineWidth: 1)
                            )
                            .cornerRadius(6)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
            }
            settingsDivider
            settingsRow("Environment") {
                Menu {
                    ForEach(ConnectionEnvironment.allCases, id: \.self) { item in
                        Button {
                            env = item
                            if !userCustomizedSafeMode {
                                safeMode = item == .production ? "guarded" : (item == .staging ? "alert" : "off")
                            }
                        } label: {
                            HStack {
                                Text(item == .production ? "Production" : (item == .staging ? "Staging" : "Local"))
                                if item == env { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(env.accent)
                            .frame(width: 7, height: 7)
                        Text(environmentDisplay)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Sync Vault") {
                Menu {
                    ForEach(state.availableSyncVaults.filter { $0.canWrite }) { vault in
                        Button {
                            syncScope = vault.scope
                        } label: {
                            HStack {
                                Text(vault.label)
                                if vault.scope == syncScope { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: syncScope == "personal" ? "person" : "person.3")
                            .font(.system(size: 11))
                            .foregroundStyle(QryBasePalette.brandEmerald)
                        Text(state.syncVaultDisplayLabel(for: syncScope))
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }

        // Connection Section
        settingsSectionHeader("Connection")
        settingsCard {
            if engine.isFileBased {
                settingsRow("Storage") {
                    Menu {
                        Button {
                            sqliteInMemory = false
                            if sqlitePath == ":memory:" { sqlitePath = "" }
                        } label: {
                            HStack {
                                Text("File on Disk")
                                if !sqliteInMemory { Image(systemName: "checkmark") }
                            }
                        }
                        Button {
                            sqliteInMemory = true
                            sqlitePath = ":memory:"
                        } label: {
                            HStack {
                                Text("In-Memory (:memory:)")
                                if sqliteInMemory { Image(systemName: "checkmark") }
                            }
                        }
                    } label: {
                        inlineMenuLabel(sqliteInMemory ? "In-Memory (:memory:)" : "File on Disk")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                if !sqliteInMemory {
                    settingsDivider
                    settingsRow("File Path") {
                        HStack(spacing: 8) {
                            TextField("/path/to/database.sqlite", text: $sqlitePath)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 12.5, design: .monospaced))
                                .foregroundStyle(t.text)
                            Button("Browse…") {
                                let panel = NSOpenPanel()
                                panel.title = "Choose SQLite Database File"
                                panel.canChooseFiles = true
                                panel.canChooseDirectories = false
                                if panel.runModal() == .OK, let url = panel.url {
                                    sqlitePath = url.path
                                    if name == "Local SQLite" || name.isEmpty {
                                        name = url.deletingPathExtension().lastPathComponent
                                    }
                                }
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                    }
                }
            } else {
                settingsRow("Address") {
                    Menu {
                        ForEach(ConnectionAddressMode.allCases, id: \.self) { mode in
                            Button {
                                addressMode = mode
                            } label: {
                                HStack {
                                    Text(mode.rawValue)
                                    if mode == addressMode { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        inlineMenuLabel(addressMode.rawValue)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                if addressMode == .hostAndPort {
                    settingsDivider
                    settingsRow("Host") {
                        TextField("127.0.0.1", text: $host)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)
                    }
                    settingsDivider
                    settingsRow("Port") {
                        TextField(String(engine.defaultPort), text: $port)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13).monospacedDigit())
                            .foregroundStyle(t.text)
                            .frame(width: 90)
                    }
                    settingsDivider
                    settingsRow(engine == .kafka ? "Cluster / Namespace" : "Database") {
                        TextField(
                            engine == .redis ? "db0" : (engine == .kafka ? "kafka" : "postgres"),
                            text: $database
                        )
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)
                    }
                } else {
                    settingsDivider
                    settingsRow("URL") {
                        TextField(
                            engine == .redis
                                ? "rediss://default:pass@host:6379/0"
                                : (engine == .kafka
                                    ? "kafkas://user:pass@broker:9092?sasl=SCRAM-SHA-256"
                                    : "postgres://user:pass@host:5432/postgres?sslmode=require"),
                            text: $connectionURLInput
                        )
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                    }
                    settingsDivider
                    settingsRow("Parse URL") {
                        Button("Apply into Fields") {
                            applyConnectionURL(connectionURLInput)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
            }
        }

        // Authentication Section (network engines)
        if !engine.isFileBased {
            settingsSectionHeader("Authentication")
            settingsCard {
                settingsRow("Method") {
                    if engine == .kafka {
                        Menu {
                            ForEach([
                                ("none", "None (No Auth)"),
                                ("PLAIN", "SASL / PLAIN"),
                                ("SCRAM-SHA-256", "SASL / SCRAM-SHA-256"),
                                ("SCRAM-SHA-512", "SASL / SCRAM-SHA-512"),
                            ], id: \.0) { code, label in
                                Button {
                                    saslMechanism = code
                                } label: {
                                    HStack {
                                        Text(label)
                                        if saslMechanism == code { Image(systemName: "checkmark") }
                                    }
                                }
                            }
                        } label: {
                            inlineMenuLabel(saslMechanism == "none" ? "None" : "SASL / \(saslMechanism)")
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .fixedSize()
                    } else {
                        inlineMenuLabel("Password")
                    }
                }
                settingsDivider
                settingsRow("Credentials") {
                    Menu {
                        Button {
                            promptPasswordOnConnect = false
                        } label: {
                            HStack {
                                Text("Enter Below")
                                if !promptPasswordOnConnect { Image(systemName: "checkmark") }
                            }
                        }
                        Button {
                            promptPasswordOnConnect = true
                        } label: {
                            HStack {
                                Text("Prompt on Connect")
                                if promptPasswordOnConnect { Image(systemName: "checkmark") }
                            }
                        }
                    } label: {
                        inlineMenuLabel(promptPasswordOnConnect ? "Prompt on Connect" : "Enter Below")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                settingsDivider
                settingsRow("Username") {
                    TextField(
                        engine == .redis ? "default (optional)" : (engine == .kafka ? "SASL username (optional)" : "postgres"),
                        text: $user
                    )
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                if !promptPasswordOnConnect {
                    settingsDivider
                    settingsRow("Save Password") {
                        Menu {
                            Button {
                                savePasswordInKeychain = true
                            } label: {
                                HStack {
                                    Text("In Keychain")
                                    if savePasswordInKeychain { Image(systemName: "checkmark") }
                                }
                            }
                            Button {
                                savePasswordInKeychain = false
                            } label: {
                                HStack {
                                    Text("Session Only")
                                    if !savePasswordInKeychain { Image(systemName: "checkmark") }
                                }
                            }
                        } label: {
                            inlineMenuLabel(savePasswordInKeychain ? "In Keychain" : "Session Only")
                        }
                        .menuStyle(.borderlessButton)
                        .fixedSize()
                    }
                    settingsDivider
                    settingsRow("Password") {
                        HStack(spacing: 8) {
                            Group {
                                if showPassword {
                                    TextField("Password", text: $password)
                                } else {
                                    SecureField("Password", text: $password)
                                }
                            }
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)

                            Button {
                                showPassword.toggle()
                            } label: {
                                Image(systemName: showPassword ? "eye.slash" : "eye")
                                    .font(.system(size: 13))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                            .help(showPassword ? "Hide Password" : "Show Password")
                        }
                    }
                }
            }
        }
    }

    // MARK: - Tab 2: SSH & Proxies
    @ViewBuilder
    private var sshProxiesTabContent: some View {
        settingsCard {
            settingsRow("SSH Tunnel") {
                Toggle("", isOn: $sshEnabled)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
            if sshEnabled {
                settingsDivider
                settingsRow("SSH Host") {
                    TextField("bastion.example.com", text: $sshHost)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                settingsDivider
                settingsRow("SSH Port") {
                    TextField("22", text: $sshPort)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13).monospacedDigit())
                        .foregroundStyle(t.text)
                        .frame(width: 80)
                }
                settingsDivider
                settingsRow("SSH Username") {
                    TextField("ubuntu", text: $sshUser)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                settingsDivider
                settingsRow("Private Key") {
                    HStack(spacing: 8) {
                        TextField("~/.ssh/id_ed25519", text: $sshKeyPath)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(t.text)
                        Button("Browse…") {
                            let panel = NSOpenPanel()
                            panel.title = "Choose SSH Private Key"
                            panel.canChooseFiles = true
                            panel.showsHiddenFiles = true
                            if panel.runModal() == .OK, let url = panel.url {
                                sshKeyPath = url.path
                            }
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
            }
        }
        settingsFootnote(
            "SSH bastion settings are stored securely with this connection profile. Direct TCP/TLS transport is used when connecting directly; SSH keys are never written to plaintext config files."
        )
    }

    // MARK: - Tab 3: SSL/TLS
    @ViewBuilder
    private var sslTlsTabContent: some View {
        if engine.isFileBased {
            settingsCard {
                settingsRow("Transport Encryption") {
                    Text("Not applicable (Local embedded file)")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.muted)
                }
            }
        } else {
            settingsCard {
                settingsRow("TLS Mode") {
                    Menu {
                        ForEach(["prefer", "require", "verify_ca", "verify_full", "disable"], id: \.self) { mode in
                            Button {
                                tlsMode = mode
                            } label: {
                                HStack {
                                    Text(labelForTlsMode(mode))
                                    if mode == tlsMode { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        inlineMenuLabel(tlsModeDisplay)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                settingsDivider
                settingsRow("CA Certificate (.pem)") {
                    HStack(spacing: 8) {
                        Text(tlsCaPath.isEmpty ? "System Roots (Default)" : URL(fileURLWithPath: tlsCaPath).lastPathComponent)
                            .font(.system(size: 12.5, design: tlsCaPath.isEmpty ? .default : .monospaced))
                            .foregroundStyle(tlsCaPath.isEmpty ? t.muted : t.text)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Button("Choose…") {
                            let panel = NSOpenPanel()
                            panel.title = "Choose CA Certificate Bundle (.pem / .crt)"
                            panel.canChooseFiles = true
                            if panel.runModal() == .OK, let url = panel.url {
                                tlsCaPath = url.path
                            }
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        if !tlsCaPath.isEmpty {
                            Button("Clear") { tlsCaPath = "" }
                                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                    }
                }
            }
            settingsFootnote(
                "Require & Prefer encrypt the connection with TLS 1.2/1.3 and work out of the box with AWS Lightsail/RDS, Supabase, and Neon without requiring a custom CA bundle. Use Verify CA or Verify Full with a custom .pem CA file for strict certificate pinning."
            )
        }
    }

    // MARK: - Tab 4: Appearance
    @ViewBuilder
    private var appearanceTabContent: some View {
        settingsCard {
            settingsRow("Environment") {
                Menu {
                    ForEach(ConnectionEnvironment.allCases, id: \.self) { item in
                        Button {
                            env = item
                            if !userCustomizedSafeMode {
                                safeMode = item == .production ? "guarded" : (item == .staging ? "alert" : "off")
                            }
                        } label: {
                            HStack {
                                Text(item == .production ? "Production" : (item == .staging ? "Staging" : "Local"))
                                if item == env { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Circle().fill(env.accent).frame(width: 8, height: 8)
                        Text(environmentDisplay)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }

        settingsSectionHeader("Workspace Banner Preview")
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Spacer(minLength: 6)
                Text("\(env.label) | \(engine.badge) : \(headerTitle) : \(database.isEmpty ? "postgres" : database)")
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 6)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 28)
            .background(env.bannerBackground)
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(env.bannerBorder, lineWidth: 1)
            )
            .cornerRadius(6)
        }
        .padding(14)
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    // MARK: - Tab 5: Safe Mode
    @ViewBuilder
    private var safeModeTabContent: some View {
        settingsCard {
            settingsRow("Protection Level") {
                Menu {
                    ForEach(["off", "alert", "guarded"], id: \.self) { level in
                        Button {
                            safeMode = level
                            userCustomizedSafeMode = true
                        } label: {
                            HStack {
                                Text(level.capitalized)
                                if level == safeMode { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel(safeModeDisplay)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Read-Only Connection") {
                Toggle("", isOn: $readOnly)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
        }
        settingsFootnote(
            "Guarded requires Touch ID / device authentication for destructive SQL and staged commits. Alert previews and confirms writes. Read-Only enforces read-only sessions and blocks grid edits and write/DDL statements."
        )
    }

    // MARK: - Tab 6: AI & MCP
    @ViewBuilder
    private var aiMcpTabContent: some View {
        settingsCard {
            settingsRow("Share Schema with AI Assistant") {
                Toggle("", isOn: $allowAiSchema)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
            settingsDivider
            settingsRow("Allow Read-Only Local MCP") {
                Toggle("", isOn: $allowMcpReadOnly)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
        }
        settingsFootnote(
            "QryBase never transmits table rows or credentials to AI providers. Disabling schema sharing blocks Assistant SQL generation for this connection."
        )
    }

    // MARK: - Tab 7: Startup
    @ViewBuilder
    private var startupTabContent: some View {
        settingsCard {
            settingsRow("Default Database") {
                TextField(engine == .redis ? "db0" : "postgres", text: $database)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity)
            }
        }

        if engine != .redis && engine != .kafka {
            settingsSectionHeader("Startup SQL (Optional)")
            VStack(spacing: 0) {
                SyntaxHighlightedQueryEditor(
                    text: $startupSql,
                    dialect: engine.dialect,
                    isDarkMode: state.isDarkMode,
                    fontSize: 12,
                    backgroundHex: t.isDark ? 0x222222 : 0xFFFFFF
                )
                .frame(height: 82)
            }
            .background(t.panel)
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(t.border, lineWidth: 1)
            )
            .cornerRadius(10)
            settingsFootnote(
                "Executed once immediately after opening the session (e.g. SET search_path TO public;)."
            )
        }

        settingsSectionHeader("Before Connect Shell Script (Optional)")
        VStack(alignment: .leading, spacing: 0) {
            TextEditor(text: $preConnectScript)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(t.text)
                .scrollContentBackground(.hidden)
                .padding(8)
                .frame(height: 84)
        }
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
        settingsFootnote(
            "Runs via /bin/zsh -l BEFORE opening the database socket (ideal for starting cloudflared, kubectl port-forward, aws ssm, or custom tunnels)."
        )

        settingsSectionHeader("After Disconnect Shell Script (Optional)")
        VStack(alignment: .leading, spacing: 0) {
            TextEditor(text: $postDisconnectScript)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(t.text)
                .scrollContentBackground(.hidden)
                .padding(8)
                .frame(height: 84)
        }
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
        settingsFootnote(
            "Guaranteed cleanup: runs on disconnect, window close, quit, AND Force Quit (via detached watchdog). Available vars: $QRYBASE_HOST, $QRYBASE_PORT, $QRYBASE_DATABASE, $QRYBASE_ENGINE, $QRYBASE_PHASE."
        )

        settingsCard {
            settingsRow("Before-Script Timeout") {
                Menu {
                    ForEach([10, 15, 30, 60, 120, 300], id: \.self) { secs in
                        Button {
                            preConnectTimeoutSeconds = secs
                        } label: {
                            HStack {
                                Text("\(secs) seconds")
                                if preConnectTimeoutSeconds == secs { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel("\(preConnectTimeoutSeconds) seconds")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }
        .padding(.top, 8)
    }

    // MARK: - Tab 8: Advanced
    @ViewBuilder
    private var advancedTabContent: some View {
        settingsCard {
            settingsRow("Connect Timeout") {
                Menu {
                    ForEach([5, 10, 15, 30, 60], id: \.self) { secs in
                        Button {
                            connectTimeoutSeconds = secs
                        } label: {
                            HStack {
                                Text("\(secs) seconds")
                                if connectTimeoutSeconds == secs { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel("\(connectTimeoutSeconds) seconds")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Import from Clipboard URL") {
                Button("Paste & Parse URL") {
                    if let clip = NSPasteboard.general.string(forType: .string) {
                        applyConnectionURL(clip)
                    } else {
                        testFeedback = "Clipboard does not contain text."
                        testFailed = true
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
            settingsDivider
            settingsRow("Reset Defaults") {
                Button("Reset Settings") {
                    resetToDefaults()
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
        }
    }

    // MARK: - Test Feedback Banner & Footer
    private var testFeedbackBanner: some View {
        HStack(spacing: 8) {
            if isTesting {
                ProgressView()
                    .controlSize(.small)
                Text("Testing connection to \(engine == .sqlite ? sqlitePath : "\(host):\(port)")…")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
            } else {
                Image(systemName: testFailed ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.system(size: 12.5))
                    .foregroundStyle(testFailed ? Color(hex: 0xE5484D) : t.emerald)
                Text(testFeedback)
                    .font(.system(size: 12))
                    .foregroundStyle(testFailed ? Color(hex: 0xE5484D) : t.emerald)
                    .lineLimit(3)
                    .textSelection(.enabled)
            }
            Spacer(minLength: 8)
            if !isTesting && testFailed && engine != .sqlite && tlsMode == "disable" {
                let lower = testFeedback.lowercased()
                if lower.contains("no encryption") || lower.contains("ssl is required") || lower.contains("pg_hba.conf") {
                    Button("Use TLS Require & Retry") {
                        tlsMode = "require"
                        runConnectionTest()
                    }
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(t.emerald)
                    .cornerRadius(6)
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(t.rail)
    }

    private var footerBar: some View {
        HStack(spacing: 10) {
            Menu {
                Button("Paste Connection URL from Clipboard") {
                    if let clip = NSPasteboard.general.string(forType: .string) {
                        applyConnectionURL(clip)
                    }
                }
                Button("Save & Connect Now") {
                    saveConnection(connectImmediately: true)
                }
                Divider()
                Button("Reset Settings to Defaults") {
                    resetToDefaults()
                }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(t.text)
                    .frame(width: 28, height: 28)
                    .background(t.panel)
                    .overlay(Circle().stroke(t.border, lineWidth: 1))
                    .clipShape(Circle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More Connection Actions")

            Button(isTesting ? "Testing…" : "Test Connection") {
                runConnectionTest()
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            .disabled(isTesting)

            if engine == .kafka {
                Menu {
                    Button("Import from Redpanda (YAML / rpk)…") {
                        pickAndImportKafkaConfig(format: "redpanda", title: "Select Redpanda Console YAML or rpk.yaml")
                    }
                    Button("Import from Lenses.io (YAML / JSON)…") {
                        pickAndImportKafkaConfig(format: "lenses", title: "Select Lenses.io Kafka Connection Export")
                    }
                    Button("Import Kafka client.properties…") {
                        pickAndImportKafkaConfig(format: "properties", title: "Select Kafka client.properties")
                    }
                    Divider()
                    Button("Paste Config from Clipboard") {
                        if let clip = NSPasteboard.general.string(forType: .string) {
                            applyImportedKafkaConfig(clip, format: "auto")
                        } else {
                            testFeedback = "Clipboard is empty."
                            testFailed = true
                        }
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "square.and.arrow.down")
                            .font(.system(size: 11))
                        Text("Import Config")
                            .font(.system(size: 12, weight: .medium))
                        Image(systemName: "chevron.down")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                    .foregroundStyle(t.text)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(t.panel)
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).stroke(t.border, lineWidth: 1))
                    .cornerRadius(6)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Import brokers, TLS, and SASL settings from Redpanda, Lenses.io, or Kafka client.properties")
            }

            Spacer()

            Button("Cancel") {
                testTask?.cancel()
                state.editingConnection = nil
                state.showCreateConnectionModal = false
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            .keyboardShortcut(.cancelAction)

            Button("Save") {
                saveConnection(connectImmediately: false)
            }
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .background(env.accent)
            .cornerRadius(6)
            .buttonStyle(.plain)
            .keyboardShortcut(.defaultAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(t.toolbar)
    }

    // MARK: - Pure-Neutral Settings Card Primitives
    private func settingsCard<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            content()
        }
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    private func settingsRow<Control: View>(_ label: String, @ViewBuilder control: () -> Control) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 13))
                .foregroundStyle(t.text)
                .fixedSize(horizontal: true, vertical: false)
            Spacer(minLength: 12)
            control()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 38)
    }

    private var settingsDivider: some View {
        Rectangle()
            .fill(t.border.opacity(0.75))
            .frame(height: 1)
            .padding(.leading, 14)
    }

    private func settingsSectionHeader(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(t.text)
            .padding(.top, 16)
            .padding(.bottom, 7)
            .padding(.leading, 2)
    }

    private func settingsFootnote(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11.5))
            .foregroundStyle(t.muted)
            .padding(.top, 8)
            .padding(.horizontal, 4)
    }

    private func inlineMenuLabel(_ title: String) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.system(size: 13))
                .foregroundStyle(t.text)
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(t.muted)
        }
    }

    private func labelForTlsMode(_ mode: String) -> String {
        switch mode {
        case "prefer": return "Prefer (TLS if available)"
        case "require": return "Require (Encrypt — AWS RDS / Cloud)"
        case "verify_ca": return "Verify CA"
        case "verify_full": return "Verify Full (CA + Hostname)"
        case "disable": return "Disable (Plaintext)"
        default: return mode
        }
    }
}

struct PasswordPromptSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var password: String = ""
    @State private var showPassword: Bool = false
    @State private var saveInKeychain: Bool = false

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        let conn = state.passwordPromptConnection
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Authenticate \(conn?.name ?? "Database")")
                        .font(.system(size: 15.5, weight: .bold))
                        .foregroundStyle(t.text)
                    Text("Passwords stay encrypted in memory or your macOS Keychain.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                }
                Spacer()
                QBModalCloseButton(theme: t) {
                    password = ""
                    state.showPasswordPromptModal = false
                    state.passwordPromptConnection = nil
                }
            }

            if let conn {
                Text("\(conn.engine.displayName) · \(conn.host):\(conn.port) · \(conn.username)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(conn.environment.accent)
            }

            HStack(spacing: 8) {
                QBTextInputField(placeholder: "Database Password", text: $password, icon: "lock.fill", isSecure: !showPassword, theme: t) {
                    submit()
                }
                Button {
                    showPassword.toggle()
                } label: {
                    Image(systemName: showPassword ? "eye.slash" : "eye")
                        .font(.system(size: 13))
                        .foregroundStyle(t.muted)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
            }

            Toggle("Save password in macOS Keychain", isOn: $saveInKeychain)
                .font(.system(size: 12))
                .foregroundStyle(t.text)

            HStack {
                Spacer()
                Button("Cancel") {
                    password = ""
                    state.showPasswordPromptModal = false
                    state.passwordPromptConnection = nil
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Button("Connect") { submit() }
                    .buttonStyle(.borderedProminent)
                    .tint(conn?.environment.accent ?? QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 440)
        .background(t.panel)
        .onAppear {
            if let conn = state.passwordPromptConnection {
                saveInKeychain = conn.savePasswordInKeychain && !conn.promptPasswordOnConnect
            }
        }
    }

    private func submit() {
        guard var conn = state.passwordPromptConnection else { return }
        let pw = password
        password = ""
        if saveInKeychain && !pw.isEmpty {
            conn.savePasswordInKeychain = true
            conn.promptPasswordOnConnect = false
            state.addConnection(conn, password: pw)
        }
        state.showPasswordPromptModal = false
        state.passwordPromptConnection = nil
        Task { await state.openConnectionAsync(conn, password: pw) }
    }
}

/// Pure-neutral 2-pane AI Assistant Settings modal supporting:
/// - OpenAI (API Key OR official "Sign in with ChatGPT" OAuth 2.0 PKCE)
/// - Google Gemini (AI Studio API Key OR official Google OAuth 2.0 PKCE)
/// - Claude / Anthropic (API Key ONLY — OAuth strictly blocked to protect user accounts)
/// - Ollama (Local, zero key) & OpenAI-Compatible custom gateways
/// - Offline Local Schema Helper
struct AiSettingsSheet: View {
    @ObservedObject var state: QryBaseAppState

    @State private var selectedProvider: AiProviderChoice = .openAI
    @State private var model: String = ""
    @State private var baseURL: String = ""
    @State private var authMode: AiAuthModeChoice = .apiKey
    @State private var apiKey: String = ""
    @State private var showApiKey: Bool = false
    @State private var oauthClientID: String = ""
    @State private var oauthClientSecret: String = ""
    @State private var showOAuthSecret: Bool = false
    @State private var googleProjectID: String = ""
    @State private var cloudflareAccountID: String = ""
    @State private var oauthEmail: String? = nil

    @State private var isTesting: Bool = false
    @State private var isOAuthPending: Bool = false
    @State private var activeOAuthFlowID: UInt64 = 0
    @State private var feedback: String = ""
    @State private var feedbackIsError: Bool = false
    @State private var didLoadInitial: Bool = false

    private var t: QryBaseTheme { state.theme }

    private func loadFields(for provider: AiProviderChoice) {
        let cfg = state.aiSettings(for: provider)
        model = cfg.model.isEmpty ? provider.defaultModel : cfg.model
        baseURL = cfg.baseURL.isEmpty ? provider.defaultBaseURL : cfg.baseURL
        authMode = provider.supportsOAuth ? cfg.authMode : .apiKey
        apiKey = state.loadAiApiKey(for: provider)
        showApiKey = false
        oauthClientID = cfg.oauthClientID
        oauthClientSecret = state.loadAiOAuthClientSecret(for: provider)
        showOAuthSecret = false
        googleProjectID = cfg.googleProjectID
        cloudflareAccountID = cfg.cloudflareAccountID
        oauthEmail = cfg.oauthEmail
        feedback = ""
        feedbackIsError = false
    }

    private func draftSettings() -> AiProviderSettings {
        let existing = state.aiSettings(for: selectedProvider)
        return AiProviderSettings(
            model: model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? selectedProvider.defaultModel
                : model.trimmingCharacters(in: .whitespacesAndNewlines),
            baseURL: baseURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? selectedProvider.defaultBaseURL
                : baseURL.trimmingCharacters(in: .whitespacesAndNewlines),
            authMode: selectedProvider.supportsOAuth ? authMode : .apiKey,
            oauthClientID: oauthClientID.trimmingCharacters(in: .whitespacesAndNewlines),
            googleProjectID: googleProjectID.trimmingCharacters(in: .whitespacesAndNewlines),
            cloudflareAccountID: cloudflareAccountID.trimmingCharacters(in: .whitespacesAndNewlines),
            oauthEmail: oauthEmail,
            oauthExpiresAtUnix: existing.oauthExpiresAtUnix
        )
    }

    private func persistCurrentDraft(activate: Bool) {
        state.saveAiProviderConfig(
            provider: selectedProvider,
            settings: draftSettings(),
            apiKey: apiKey,
            oauthClientSecret: selectedProvider.supportsOAuth ? oauthClientSecret : nil,
            activate: activate
        )
    }

    private func cancelPendingOAuth() {
        if activeOAuthFlowID != 0 {
            state.cancelAiOAuthFlow(activeOAuthFlowID)
            activeOAuthFlowID = 0
        }
        isOAuthPending = false
    }

    private func startOAuthSignIn() {
        guard selectedProvider.supportsOAuth else { return }
        let cid = oauthClientID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cid.isEmpty else {
            feedback = selectedProvider == .openAI
                ? "Enter your OpenAI OAuth App Client ID (oaiapp_…) before signing in."
                : "Enter your Google Cloud OAuth Desktop Client ID before signing in."
            feedbackIsError = true
            return
        }
        let secret = oauthClientSecret.trimmingCharacters(in: .whitespacesAndNewlines)
        let provider = selectedProvider
        persistCurrentDraft(activate: false)
        cancelPendingOAuth()
        isOAuthPending = true
        feedback = "Opening browser for \(provider == .openAI ? "ChatGPT" : "Google") sign-in…"
        feedbackIsError = false

        Task {
            do {
                let start = try await state.startAiOAuthFlowAsync(
                    provider: provider,
                    clientID: cid,
                    clientSecret: secret
                )
                activeOAuthFlowID = start.flow_id
                if let url = URL(string: start.authorize_url) {
                    NSWorkspace.shared.open(url)
                }
                feedback = "Waiting for browser callback on \(start.redirect_uri)…"
                let tok = try await state.completeAiOAuthFlowAsync(
                    provider: provider,
                    flowID: start.flow_id,
                    clientID: cid,
                    clientSecret: secret
                )
                activeOAuthFlowID = 0
                isOAuthPending = false
                oauthEmail = tok.email
                authMode = .oauth
                feedback = tok.email.map { "Signed in as \($0) (saved securely in macOS Keychain)." }
                    ?? "Signed in successfully (saved securely in macOS Keychain)."
                feedbackIsError = false
            } catch {
                activeOAuthFlowID = 0
                isOAuthPending = false
                feedback = error.localizedDescription
                feedbackIsError = true
            }
        }
    }

    private func runConnectionTest() {
        guard !isTesting else { return }
        let provider = selectedProvider
        let draft = draftSettings()
        let keyOverride = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        isTesting = true
        feedback = "Testing \(provider.shortName)…"
        feedbackIsError = false

        Task {
            let result = await state.testAiProviderAsync(
                provider: provider,
                settings: draft,
                apiKeyOverride: (provider == .openAI || provider == .gemini) && draft.authMode == .oauth
                    ? nil
                    : keyOverride
            )
            isTesting = false
            switch result {
            case .success(let msg):
                feedback = msg
                feedbackIsError = false
            case .failure(let err):
                feedback = err.localizedDescription
                feedbackIsError = true
            }
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: 16) {
                providerSidebar
                providerDetailPane
            }
            .padding(.horizontal, 14)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(t.canvas)

            if isTesting || isOAuthPending || !feedback.isEmpty {
                Rectangle().fill(t.border).frame(height: 1)
                HStack(spacing: 8) {
                    if isTesting || isOAuthPending {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: feedbackIsError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                            .font(.system(size: 12))
                            .foregroundStyle(feedbackIsError ? Color(hex: 0xE5484D) : t.emerald)
                    }
                    Text(feedback)
                        .font(.system(size: 11.5))
                        .foregroundStyle(feedbackIsError ? Color(hex: 0xE5484D) : t.text)
                        .lineLimit(2)
                        .textSelection(.enabled)
                    Spacer()
                    if isOAuthPending {
                        Button("Cancel Login") {
                            cancelPendingOAuth()
                            feedback = "Browser sign-in cancelled."
                            feedbackIsError = false
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(t.toolbar)
            }

            Rectangle().fill(t.border).frame(height: 1)

            HStack(spacing: 10) {
                Button {
                    runConnectionTest()
                } label: {
                    HStack(spacing: 6) {
                        if isTesting {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "antenna.radiowaves.left.and.right")
                                .font(.system(size: 11.5))
                        }
                        Text(isTesting ? "Testing…" : "Test Connection")
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(isTesting || isOAuthPending)

                Spacer()

                Button("Cancel") {
                    cancelPendingOAuth()
                    state.showAiSettingsModal = false
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                Button("Save & Use \(selectedProvider.shortName)") {
                    cancelPendingOAuth()
                    persistCurrentDraft(activate: true)
                    state.setStatus("AI Assistant set to \(selectedProvider.rawValue) (\(draftSettings().model))")
                    state.showAiSettingsModal = false
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
                .disabled(isOAuthPending)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(t.panel)
        }
        .frame(width: 740, height: 590)
        .background(t.canvas)
        .onAppear {
            guard !didLoadInitial else { return }
            didLoadInitial = true
            selectedProvider = state.aiProvider == .localOffline ? .openAI : state.aiProvider
            loadFields(for: selectedProvider)
        }
        .onDisappear {
            cancelPendingOAuth()
        }
    }

    private var providerSidebar: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("AI PROVIDERS")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(t.muted)
                .padding(.horizontal, 10)
                .padding(.top, 4)
                .padding(.bottom, 4)

            ForEach(AiProviderChoice.allCases, id: \.self) { provider in
                let isSelected = (selectedProvider == provider)
                let isConfigured = state.isAiProviderConfigured(provider)
                let isActive = (state.aiProvider == provider)
                Button {
                    if selectedProvider != provider {
                        persistCurrentDraft(activate: false)
                        cancelPendingOAuth()
                        selectedProvider = provider
                        loadFields(for: provider)
                    }
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: provider.iconName)
                            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? QryBasePalette.brandEmerald : t.text.opacity(0.85))
                            .frame(width: 18, alignment: .center)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(provider.rawValue)
                                .font(.system(size: 12.5, weight: isSelected ? .semibold : .regular))
                                .foregroundStyle(isSelected ? QryBasePalette.brandEmerald : t.text)
                                .lineLimit(1)
                            Text(providerSubtitle(provider))
                                .font(.system(size: 10))
                                .foregroundStyle(t.muted)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 4)
                        if isActive {
                            Text("ON")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                        } else if isConfigured && provider != .localOffline {
                            Circle()
                                .fill(t.emerald)
                                .frame(width: 6, height: 6)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(isSelected ? QryBasePalette.brandEmerald.opacity(t.isDark ? 0.16 : 0.12) : Color.clear)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            Spacer()

            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 5) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 11))
                        .foregroundStyle(t.emerald)
                    Text("Keychain Vault")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(t.text)
                }
                Text("Keys & OAuth tokens stay strictly in macOS Keychain. Schema only — row data is never sent.")
                    .font(.system(size: 10))
                    .foregroundStyle(t.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(9)
            .background(t.canvas)
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(t.border, lineWidth: 1))
            .cornerRadius(7)
        }
        .padding(8)
        .frame(width: 232)
        .frame(maxHeight: .infinity)
        .background(t.rail)
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(t.border, lineWidth: 1))
        .cornerRadius(10)
    }

    private func providerSubtitle(_ provider: AiProviderChoice) -> String {
        switch provider {
        case .qryBaseFree: return "Zero-Config · 25 Free/Day"
        case .openAI: return "API Key · ChatGPT Login"
        case .gemini: return "AI Studio · Google OAuth"
        case .anthropic: return "API Key Only"
        case .cloudflare: return "Own Free 10k Neurons/Day"
        case .ollama: return "Free Local Models"
        case .openAICompatible: return "OpenRouter · Groq · Custom"
        case .localOffline: return "Zero Network Fallback"
        }
    }

    private var providerDetailPane: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(selectedProvider.rawValue)
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(t.text)
                    Text(providerDescription(selectedProvider))
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                }
                Spacer()
            }
            .padding(.top, 2)
            .padding(.bottom, 12)

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if selectedProvider == .localOffline {
                        aiCard {
                            HStack(alignment: .top, spacing: 10) {
                                Image(systemName: "bolt.horizontal.circle.fill")
                                    .font(.system(size: 18))
                                    .foregroundStyle(t.emerald)
                                VStack(alignment: .leading, spacing: 4) {
                                    Text("Built-In Offline Schema Helper")
                                        .font(.system(size: 13, weight: .semibold))
                                        .foregroundStyle(t.text)
                                    Text("Generates basic SELECT, COUNT/GROUP BY, and NULL-check queries directly from your introspected table schema with zero network calls and zero API keys.")
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(t.muted)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                            .padding(12)
                        }
                    } else {
                        authSectionCard
                        modelAndEndpointCard
                    }
                    privacySectionCard
                }
                .padding(.bottom, 10)
                .padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func providerDescription(_ provider: AiProviderChoice) -> String {
        switch provider {
        case .qryBaseFree: return "Built-in daily free Cloudflare Workers AI tier via QryBase Cloud (no API key needed)"
        case .openAI: return "GPT-4.1, GPT-5 & o4-mini via API key or official Sign in with ChatGPT"
        case .gemini: return "Gemini 2.5 Flash/Pro via free AI Studio key or Google Cloud OAuth"
        case .anthropic: return "Claude Sonnet 4.6, Opus 4.6 & Haiku 4.5 via official API key"
        case .cloudflare: return "Bring your own Cloudflare Workers AI token (10,000 free Neurons/day)"
        case .ollama: return "Run local open-weight SQL models on your Mac with zero cost"
        case .openAICompatible: return "Any OpenAI-compatible gateway (OpenRouter, Groq, DeepSeek, LM Studio)"
        case .localOffline: return "Deterministic local SQL templates from active table metadata"
        }
    }

    @ViewBuilder
    private var authSectionCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("AUTHENTICATION")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(t.muted)

            aiCard {
                VStack(alignment: .leading, spacing: 0) {
                    if selectedProvider.supportsOAuth {
                        aiRow("Sign-In Method") {
                            Picker("", selection: $authMode) {
                                Text(selectedProvider == .gemini ? "API Key (Free Tier)" : "API Key")
                                    .tag(AiAuthModeChoice.apiKey)
                                Text(selectedProvider == .openAI ? "Sign in with ChatGPT" : "Sign in with Google")
                                    .tag(AiAuthModeChoice.oauth)
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .frame(width: 280)
                        }
                        Rectangle().fill(t.border).frame(height: 1)
                    }

                    if selectedProvider == .qryBaseFree {
                        aiRow("Credentials") {
                            Text("Included free daily quota (25 req/day)")
                                .font(.system(size: 12))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                        }
                    } else if selectedProvider == .ollama {
                        aiRow("Credentials") {
                            Text("Not required (local loopback)")
                                .font(.system(size: 12))
                                .foregroundStyle(t.muted)
                        }
                    } else if selectedProvider.supportsOAuth && authMode == .oauth {
                        oauthFieldsBody
                    } else {
                        apiKeyFieldsBody
                    }
                }
            }

            if selectedProvider == .qryBaseFree {
                infoNoticeBanner(
                    icon: "sparkles.rectangle.stack",
                    tint: t.emerald,
                    text: "Works out of the box using PixelHaven's daily free Cloudflare Workers AI pool via your active QryBase server (zero row data sent, zero prompt logging). Need higher volume? Plug in your own Cloudflare, OpenAI, Gemini, Claude, or Ollama key anytime."
                )
            } else if selectedProvider == .anthropic {
                infoNoticeBanner(
                    icon: "shield.lefthalf.filled",
                    tint: Color(hex: 0xD97706),
                    text: "API Key Only — Anthropic prohibits third-party OAuth or Claude Pro/Max subscription login and may ban accounts that use it. QryBase strictly uses official Anthropic API keys."
                )
            } else if selectedProvider == .cloudflare {
                infoNoticeBanner(
                    icon: "cloud.bolt.fill",
                    tint: t.emerald,
                    text: "Free Daily Tier — Cloudflare Workers AI includes 10,000 free Neurons/day (no credit card required) plus long-context Qwen Coder, Llama 4 Scout, DeepSeek & GPT-OSS edge models."
                )
            } else if selectedProvider == .openAI && authMode == .oauth {
                infoNoticeBanner(
                    icon: "checkmark.seal",
                    tint: t.emerald,
                    text: "Official OpenAI OAuth lets ChatGPT Plus/Pro/Team users consume their subscription quota directly. Register a desktop OAuth Client ID in OpenAI Platform."
                )
            } else if selectedProvider == .gemini && authMode == .oauth {
                infoNoticeBanner(
                    icon: "info.circle",
                    tint: t.muted,
                    text: "Google does not offer a sanctioned consumer Gemini Advanced subscription login for third-party apps. Google OAuth uses your Google Cloud / AI Studio project; for free personal use, switch to an AI Studio API key."
                )
            }
        }
    }

    @ViewBuilder
    private var apiKeyFieldsBody: some View {
        if selectedProvider == .cloudflare {
            aiRow("Account ID") {
                TextField("32-char Cloudflare Account ID", text: $cloudflareAccountID)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
            }
            Rectangle().fill(t.border).frame(height: 1)
        }

        aiRow(selectedProvider == .openAICompatible ? "API Key (Optional)" : (selectedProvider == .cloudflare ? "API Token" : "API Key")) {
            HStack(spacing: 8) {
                Group {
                    if showApiKey {
                        TextField(apiKeyPlaceholder, text: $apiKey)
                    } else {
                        SecureField(apiKeyPlaceholder, text: $apiKey)
                    }
                }
                .textFieldStyle(.plain)
                .multilineTextAlignment(.trailing)
                .font(.system(size: 12.5, design: .monospaced))
                .foregroundStyle(t.text)

                Button {
                    showApiKey.toggle()
                } label: {
                    Image(systemName: showApiKey ? "eye.slash" : "eye")
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted)
                }
                .buttonStyle(.plain)
            }
        }

        if let portal = selectedProvider.apiKeyPortalURL, let url = URL(string: portal) {
            Rectangle().fill(t.border).frame(height: 1)
            aiRow("Key Console") {
                Button {
                    NSWorkspace.shared.open(url)
                } label: {
                    HStack(spacing: 4) {
                        Text(selectedProvider == .gemini
                             ? "Get Free AI Studio Key"
                             : (selectedProvider == .cloudflare ? "Open Workers AI Dashboard" : "Open API Key Console"))
                            .font(.system(size: 12, weight: .medium))
                        Image(systemName: "arrow.up.right.square")
                            .font(.system(size: 11))
                    }
                    .foregroundStyle(QryBasePalette.brandEmerald)
                }
                .buttonStyle(.plain)
            }
        }
    }

    @ViewBuilder
    private var oauthFieldsBody: some View {
        let hasToken = !state.loadAiOAuthAccessToken(for: selectedProvider).isEmpty
        aiRow("Account Status") {
            if hasToken {
                HStack(spacing: 8) {
                    Circle().fill(t.emerald).frame(width: 7, height: 7)
                    Text(oauthEmail ?? "Signed in via OAuth")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(t.text)
                        .lineLimit(1)
                    Button("Sign Out") {
                        state.signOutAiOAuth(for: selectedProvider)
                        oauthEmail = nil
                        feedback = "Signed out and removed OAuth tokens from Keychain."
                        feedbackIsError = false
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
            } else {
                Text("Not signed in")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
            }
        }

        Rectangle().fill(t.border).frame(height: 1)

        aiRow("OAuth Client ID") {
            TextField(
                selectedProvider == .openAI ? "oaiapp_…" : "123456-….apps.googleusercontent.com",
                text: $oauthClientID
            )
            .textFieldStyle(.plain)
            .multilineTextAlignment(.trailing)
            .font(.system(size: 12, design: .monospaced))
            .foregroundStyle(t.text)
        }

        if selectedProvider == .gemini {
            Rectangle().fill(t.border).frame(height: 1)
            aiRow("Client Secret (Optional)") {
                HStack(spacing: 8) {
                    Group {
                        if showOAuthSecret {
                            TextField("GOCSPX-… (if desktop client requires it)", text: $oauthClientSecret)
                        } else {
                            SecureField("GOCSPX-… (optional)", text: $oauthClientSecret)
                        }
                    }
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)

                    Button {
                        showOAuthSecret.toggle()
                    } label: {
                        Image(systemName: showOAuthSecret ? "eye.slash" : "eye")
                            .font(.system(size: 12))
                            .foregroundStyle(t.muted)
                    }
                    .buttonStyle(.plain)
                }
            }
            Rectangle().fill(t.border).frame(height: 1)
            aiRow("GCP Project ID (Optional)") {
                TextField("my-gcp-project-id", text: $googleProjectID)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
            }
        }

        Rectangle().fill(t.border).frame(height: 1)

        HStack(spacing: 10) {
            if let console = selectedProvider.oauthConsoleURL, let url = URL(string: console) {
                Button {
                    NSWorkspace.shared.open(url)
                } label: {
                    HStack(spacing: 4) {
                        Text("OAuth Console")
                            .font(.system(size: 11.5))
                        Image(systemName: "arrow.up.right.square")
                            .font(.system(size: 10.5))
                    }
                    .foregroundStyle(t.muted)
                }
                .buttonStyle(.plain)
            }
            Spacer()
            Button {
                startOAuthSignIn()
            } label: {
                HStack(spacing: 6) {
                    if isOAuthPending {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: "person.badge.key.fill")
                            .font(.system(size: 11.5))
                    }
                    Text(selectedProvider == .openAI ? "Sign in with ChatGPT" : "Sign in with Google")
                        .font(.system(size: 12, weight: .semibold))
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(QryBasePalette.brandEmerald)
            .disabled(isOAuthPending)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }

    private var modelAndEndpointCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("MODEL & ENDPOINT")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(t.muted)

            aiCard {
                VStack(alignment: .leading, spacing: 0) {
                    aiRow("Model") {
                        HStack(spacing: 8) {
                            TextField(selectedProvider.defaultModel, text: $model)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 12.5, design: .monospaced))
                                .foregroundStyle(t.text)
                            Menu {
                                ForEach(selectedProvider.presetModels, id: \.self) { preset in
                                    Button {
                                        model = preset
                                    } label: {
                                        HStack {
                                            Text(preset)
                                            if model == preset { Image(systemName: "checkmark") }
                                        }
                                    }
                                }
                            } label: {
                                Text("Presets")
                                    .font(.system(size: 11.5, weight: .medium))
                                    .foregroundStyle(t.text)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 3)
                                    .background(t.hover)
                                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                                    .cornerRadius(5)
                            }
                            .menuStyle(.borderlessButton)
                            .menuIndicator(.hidden)
                            .fixedSize()
                        }
                    }

                    Rectangle().fill(t.border).frame(height: 1)

                    aiRow(selectedProvider == .qryBaseFree ? "Server Origin" : "Base URL") {
                        if selectedProvider == .qryBaseFree {
                            Text(state.cloudOrigin)
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(t.muted)
                        } else {
                            TextField(selectedProvider.defaultBaseURL, text: $baseURL)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(t.text)
                        }
                    }
                }
            }
        }
    }

    private var privacySectionCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("PRIVACY BOUNDARY")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(t.muted)

            aiCard {
                aiRow("Schema Sharing") {
                    Picker("", selection: $state.aiPrivacy) {
                        ForEach(AiPrivacyChoice.allCases, id: \.self) { p in
                            Text(p.rawValue).tag(p)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 260)
                }
            }
        }
    }

    private var apiKeyPlaceholder: String {
        switch selectedProvider {
        case .anthropic: return "sk-ant-api03-…"
        case .openAI: return "sk-proj-…"
        case .gemini: return "AIzaSy…"
        case .cloudflare: return "Cloudflare Workers AI Token"
        case .openAICompatible: return "sk-or-v1-… (optional for local)"
        default: return ""
        }
    }

    @ViewBuilder
    private func aiCard<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            content()
        }
        .background(t.panel)
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(t.border, lineWidth: 1))
        .cornerRadius(8)
    }

    @ViewBuilder
    private func aiRow<Content: View>(_ label: String, @ViewBuilder trailing: () -> Content) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 12.5))
                .foregroundStyle(t.text)
                .fixedSize()
            Spacer(minLength: 10)
            trailing()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    private func infoNoticeBanner(icon: String, tint: Color, text: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: icon)
                .font(.system(size: 12))
                .foregroundStyle(tint)
                .padding(.top, 1)
            Text(text)
                .font(.system(size: 11))
                .foregroundStyle(t.muted)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(t.rail)
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(t.border, lineWidth: 1))
        .cornerRadius(7)
    }
}

/// Pure-neutral Software Update (OTA) modal dispatched directly from `state.cloudOrigin/v2/updates/latest`.
struct UpdateSheet: View {
    @ObservedObject var state: QryBaseAppState

    private var t: QryBaseTheme { state.theme }

    private var currentVersionLabel: String {
        "v\(QryBaseUpdater.currentAppVersion) (build \(QryBaseUpdater.currentAppBuild))"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(t.rail)
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(t.border, lineWidth: 1))
                        .frame(width: 44, height: 44)
                    Image(systemName: "arrow.down.circle.fill")
                        .font(.system(size: 22))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Software Updates")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(t.text)
                    Text("Installed \(currentVersionLabel)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                        .lineLimit(1)
                }
                Spacer()
                QBModalCloseButton(theme: t) { state.showUpdateModal = false }
            }

            statusCard

            Toggle("Check for updates automatically on launch", isOn: $state.autoCheckUpdates)
                .toggleStyle(.checkbox)
                .font(.system(size: 12))
                .foregroundStyle(t.muted)

            HStack(spacing: 10) {
                Button("Check Now") {
                    Task { await state.checkForUpdatesAsync(silent: false) }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(isBusyState)

                Spacer()

                Button("Close") {
                    state.showUpdateModal = false
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                if case .available = state.updateStatus {
                    Button("Download & Verify") {
                        Task { await state.downloadAndStageUpdateAsync() }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(QryBasePalette.brandEmerald)
                } else if case .readyToInstall = state.updateStatus {
                    Button("Install & Relaunch") {
                        state.installStagedUpdateAndQuit {
                            QryBaseAppDelegate.shared?.quitApplication(force: true)
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(QryBasePalette.brandEmerald)
                }
            }
        }
        .padding(20)
        .frame(width: 500)
        .background(t.canvas)
        .onAppear {
            if !state.isCheckingForUpdates, case .idle = state.updateStatus {
                Task { await state.checkForUpdatesAsync(silent: false) }
            }
        }
    }

    private var isBusyState: Bool {
        if state.isCheckingForUpdates { return true }
        switch state.updateStatus {
        case .checking, .downloading, .verifying:
            return true
        default:
            return false
        }
    }

    @ViewBuilder
    private var statusCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            if state.isCheckingForUpdates {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Checking for updates…")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                }
            } else {
            switch state.updateStatus {
            case .idle, .checking:
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Checking for updates…")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                }

            case .upToDate(let version, let build):
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(t.emerald)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("QryBase is up to date")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(t.text)
                        Text("You are running the latest release: v\(version) (build \(build)).")
                            .font(.system(size: 11.5))
                            .foregroundStyle(t.muted)
                    }
                }

            case .disabled(let msg):
                HStack(spacing: 8) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 15))
                        .foregroundStyle(t.muted)
                    Text(msg)
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted)
                }

            case .available(let resp, let sigVerified):
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        Text("QryBase v\(resp.latest_version) (build \(resp.build_number))")
                            .font(.system(size: 13.5, weight: .bold))
                            .foregroundStyle(t.text)
                        Spacer()
                        if let art = resp.artifact {
                            Text(art.size_human)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(t.muted)
                        }
                    }

                    Text(resp.release_notes)
                        .font(.system(size: 12))
                        .foregroundStyle(t.text.opacity(0.9))
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 10) {
                        if sigVerified {
                            Label("Ed25519 Signed", systemImage: "checkmark.shield.fill")
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(t.emerald)
                        }
                        if let art = resp.artifact {
                            Label("SHA-256: \(art.sha256.prefix(12))…", systemImage: "number")
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(t.muted)
                        }
                    }
                }

            case .downloading(let progress, let received, let total):
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Downloading signed release…")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(t.text)
                        Spacer()
                        Text("\(Int(progress * 100))%")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(t.muted)
                    }
                    ProgressView(value: progress, total: 1.0)
                        .tint(QryBasePalette.brandEmerald)
                    if total > 0 {
                        Text("\(formatBytes(received)) of \(formatBytes(total))")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(t.muted)
                    }
                }

            case .verifying(let stage):
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(stage)
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.text)
                }

            case .readyToInstall(_, let version, let build):
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(t.emerald)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("QryBase v\(version) (build \(build)) verified and ready")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(t.text)
                        Text("SHA-256 digest and macOS code signature passed. Click Install & Relaunch to swap atomically.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(t.muted)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

            case .failed(let err):
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 14))
                        .foregroundStyle(Color(hex: 0xE5484D))
                        .padding(.top, 1)
                    Text(err)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Color(hex: 0xE5484D))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(t.panel)
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(t.border, lineWidth: 1))
        .cornerRadius(8)
    }

    private func formatBytes(_ n: Int64) -> String {
        let mb = Double(n) / (1024.0 * 1024.0)
        return String(format: "%.1f MB", mb)
    }
}
