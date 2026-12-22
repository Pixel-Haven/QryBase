import CQryBaseFFI
import CryptoKit
import Foundation
import Security

private final class LockedCloudCache: @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String: String] = [:]

    func get(_ key: String) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return storage[key]
    }

    func set(_ value: String, forKey key: String) {
        lock.lock()
        storage[key] = value
        lock.unlock()
    }

    func remove(_ key: String) {
        lock.lock()
        storage.removeValue(forKey: key)
        lock.unlock()
    }
}

/// Private OS Keychain store for Cloud Sync access tokens, Ed25519 DSK, and per-scope Suite `qb1` vault keys.
/// Never writes tokens, keys, or passphrases to JSON, UserDefaults, or logs.
public enum CloudSyncKeychain {
    private static let service = "dev.qrybase.cloudsync"
    private static let cache = LockedCloudCache()

    public static func save(_ value: String, account: String) {
        delete(account: account)
        guard !value.isEmpty, let data = value.data(using: .utf8) else { return }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: data,
        ]
        if SecItemAdd(query as CFDictionary, nil) == errSecSuccess {
            cache.set(value, forKey: account)
        }
    }

    public static func load(account: String) -> String? {
        if let hit = cache.get(account) {
            return hit
        }

        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data,
              let text = String(data: data, encoding: .utf8) else {
            return nil
        }
        cache.set(text, forKey: account)
        return text
    }

    public static func delete(account: String) {
        cache.remove(account)

        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        _ = SecItemDelete(query as CFDictionary)
    }

    public static func bearerAccount(origin: String) -> String { "bearer:\(origin)" }
    public static func dskAccount(origin: String) -> String { "dsk:\(origin)" }
    public static func scopeKeyAccount(origin: String, scope: String) -> String { "scope_key:\(origin):\(scope)" }
}

public struct CloudGeneratedDeviceKeys: Codable, Sendable {
    public let dsk_pkcs8_b64: String
    public let dsk_public_b64url: String
    public let dek_public_b64url: String
    public let key_device_id: String
    public let install_id: String
}

public struct CloudMeAccount: Codable, Sendable {
    public let account_id: String
    public let email: String
    public let display_name: String?
}

public struct CloudOrganization: Codable, Identifiable, Hashable, Sendable {
    public var id: String { organization_id }
    public let organization_id: String
    public let name: String
    public let slug: String
    public let role: String
    public let sync_scope: String
    public let password_sync_enabled: Bool?
    public let member_count: Int?
    public let team_count: Int?
}

public struct CloudTeam: Codable, Identifiable, Hashable, Sendable {
    public var id: String { team_id }
    public let team_id: String
    public let name: String
    public let slug: String
    public let password_sync_enabled: Bool?
    public let seat_limit: Int?
    public var syncScope: String { "team:\(team_id)" }
}

public struct CloudIncomingInvitation: Codable, Identifiable, Hashable, Sendable {
    public var id: String { "\(kind):\(invitation_id)" }
    public let kind: String
    public let invitation_id: String
    public let target_id: String
    public let target_name: String
    public let target_slug: String
    public let email: String
    public let role: String
    public let invited_by_email: String?
}

public struct CloudSyncScopeInfo: Codable, Identifiable, Hashable, Sendable {
    public var id: String { scope }
    public let scope: String
    public let scope_type: String
    public let team_id: String?
    public let role: String
    public let epoch: Int64
    public let horizon: Int64
    public let stopped: Bool
}

public struct CloudSyncScopesPayload: Codable, Sendable {
    public let scopes: [CloudSyncScopeInfo]
    public let poll_interval_seconds: Int64?
}

public struct CloudSyncWorkspace: Codable, Sendable {
    public let me: CloudMeAccount
    public let organizations: [CloudOrganization]
    public let teams: [CloudTeam]
    public let invitations: [CloudIncomingInvitation]
    public let sync: CloudSyncScopesPayload?
    public let dpop_reauth_needed: Bool?
}

public struct SyncVaultOption: Identifiable, Hashable, Sendable {
    public var id: String { scope }
    public let scope: String
    public let scopeType: String
    public let label: String
    public let badge: String
    public let role: String
    public let canWrite: Bool

    public init(scope: String, scopeType: String, label: String, badge: String, role: String) {
        self.scope = scope
        self.scopeType = scopeType
        self.label = label
        self.badge = badge
        self.role = role
        self.canWrite = role.lowercased() != "viewer"
    }
}

public struct CloudSyncPullRecord: Codable, Sendable {
    public let kind: String
    public let record_id: String
    public let version: Int64
    public let revision: Int64
    public let fields: [String: JSONAnyValue]
    public let deleted: Bool
}

public struct CloudSyncPullPayload: Codable, Sendable {
    public let scope: String
    public let epoch: Int64
    public let high_water_revision: Int64
    public let next_cursor: String
    public let has_more: Bool
    public let changes: [CloudSyncPullRecord]
    public let decrypted_secrets: [String: String]?
    public let secret_versions: [String: Int64]?
}

public struct CloudSyncPushChangeResult: Codable, Sendable {
    public let kind: String
    public let record_id: String
    public let status: String
    public let version: Int64?
    public let revision: Int64?
    public let reject_reason: String?
    public let detail: String?
}

public struct CloudSyncPushPayload: Codable, Sendable {
    public let scope: String
    public let epoch: Int64
    public let horizon: Int64
    public let results: [CloudSyncPushChangeResult]
}

/// Lightweight Sendable JSON value wrapper for decoding dynamic sync `fields` maps.
public enum JSONAnyValue: Codable, Hashable, Sendable {
    case string(String)
    case int(Int64)
    case double(Double)
    case bool(Bool)
    case null
    case other

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let b = try? c.decode(Bool.self) {
            self = .bool(b)
        } else if let i = try? c.decode(Int64.self) {
            self = .int(i)
        } else if let d = try? c.decode(Double.self) {
            self = .double(d)
        } else if let s = try? c.decode(String.self) {
            self = .string(s)
        } else {
            self = .other
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .string(let s): try c.encode(s)
        case .int(let i): try c.encode(i)
        case .double(let d): try c.encode(d)
        case .bool(let b): try c.encode(b)
        case .null, .other: try c.encodeNil()
        }
    }

    public var stringValue: String? {
        if case .string(let s) = self { return s }
        return nil
    }

    public var intValue: Int? {
        switch self {
        case .int(let i): return Int(i)
        case .double(let d): return Int(d)
        default: return nil
        }
    }

    public var boolValue: Bool? {
        if case .bool(let b) = self { return b }
        return nil
    }
}

private func syncTakeCString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
    guard let ptr else { return "" }
    defer { qb_string_free(ptr) }
    return String(cString: ptr)
}

private func syncDecodeJSON<T: Decodable>(_ raw: String) throws -> T {
    guard let data = raw.data(using: .utf8) else {
        throw CoreError(message: "Invalid UTF-8 returned from Rust sync FFI")
    }
    if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
       let err = obj["error"] as? [String: Any],
       let msg = err["message"] as? String {
        throw CoreError(code: err["code"] as? String, message: msg)
    }
    return try JSONDecoder().decode(T.self, from: data)
}

extension QryBaseCore {
    public static func syncGenerateDeviceKeys() throws -> CloudGeneratedDeviceKeys {
        let raw = syncTakeCString(qb_sync_generate_device_keys_json())
        return try syncDecodeJSON(raw)
    }

    public static func syncDeriveScopeKey(origin: String, scope: String, passphrase: String) throws -> String {
        struct Out: Codable { let scope_key_b64: String }
        let raw = origin.withCString { oPtr in
            scope.withCString { sPtr in
                passphrase.withCString { pPtr in
                    syncTakeCString(qb_sync_derive_scope_key_json(oPtr, sPtr, pPtr))
                }
            }
        }
        let out: Out = try syncDecodeJSON(raw)
        return out.scope_key_b64
    }

    public static func syncRegisterDevice(origin: String, bearer: String, bodyJSON: String) throws {
        struct Ignored: Codable { let device_id: String }
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                bodyJSON.withCString { jPtr in
                    syncTakeCString(qb_sync_register_device_json(oPtr, bPtr, jPtr))
                }
            }
        }
        let _: Ignored = try syncDecodeJSON(raw)
    }

    public static func syncFetchWorkspace(origin: String, bearer: String, dskPkcs8B64: String) throws -> CloudSyncWorkspace {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                dskPkcs8B64.withCString { dPtr in
                    syncTakeCString(qb_sync_fetch_workspace_json(oPtr, bPtr, dPtr))
                }
            }
        }
        return try syncDecodeJSON(raw)
    }

    public static func syncCreateOrganization(origin: String, bearer: String, name: String, slug: String) throws -> CloudOrganization {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                name.withCString { nPtr in
                    slug.withCString { sPtr in
                        syncTakeCString(qb_sync_create_org_json(oPtr, bPtr, nPtr, sPtr))
                    }
                }
            }
        }
        return try syncDecodeJSON(raw)
    }

    public static func syncCreateTeam(origin: String, bearer: String, name: String, slug: String, orgId: String = "") throws -> CloudTeam {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                name.withCString { nPtr in
                    slug.withCString { sPtr in
                        orgId.withCString { orgPtr in
                            syncTakeCString(qb_sync_create_team_json(oPtr, bPtr, nPtr, sPtr, orgPtr))
                        }
                    }
                }
            }
        }
        return try syncDecodeJSON(raw)
    }

    public static func syncInviteMember(
        origin: String,
        bearer: String,
        kind: String,
        targetId: String,
        email: String,
        role: String
    ) throws {
        struct Resp: Codable { let invitation_id: String }
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                kind.withCString { kPtr in
                    targetId.withCString { tPtr in
                        email.withCString { ePtr in
                            role.withCString { rPtr in
                                syncTakeCString(qb_sync_invite_member_json(oPtr, bPtr, kPtr, tPtr, ePtr, rPtr))
                            }
                        }
                    }
                }
            }
        }
        let _: Resp = try syncDecodeJSON(raw)
    }

    public static func syncRespondInvitation(
        origin: String,
        bearer: String,
        kind: String,
        invitationId: String,
        action: String
    ) throws {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                kind.withCString { kPtr in
                    invitationId.withCString { iPtr in
                        action.withCString { aPtr in
                            syncTakeCString(qb_sync_respond_invitation_json(oPtr, bPtr, kPtr, iPtr, aPtr))
                        }
                    }
                }
            }
        }
        guard let data = raw.data(using: .utf8) else {
            throw CoreError(message: "Invalid response from sync server")
        }
        if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let err = obj["error"] as? [String: Any],
           let msg = err["message"] as? String {
            throw CoreError(code: err["code"] as? String, message: msg)
        }
    }

    public static func syncPushConnection(
        origin: String,
        bearer: String,
        dskPkcs8B64: String,
        reqJSON: String
    ) throws -> CloudSyncPushPayload {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                dskPkcs8B64.withCString { dPtr in
                    reqJSON.withCString { rPtr in
                        syncTakeCString(qb_sync_push_connection_json(oPtr, bPtr, dPtr, rPtr))
                    }
                }
            }
        }
        return try syncDecodeJSON(raw)
    }

    public static func syncPullScope(
        origin: String,
        bearer: String,
        dskPkcs8B64: String,
        scope: String,
        cursor: String = "",
        scopeKeyB64: String = ""
    ) throws -> CloudSyncPullPayload {
        let raw = origin.withCString { oPtr in
            bearer.withCString { bPtr in
                dskPkcs8B64.withCString { dPtr in
                    scope.withCString { sPtr in
                        cursor.withCString { cPtr in
                            scopeKeyB64.withCString { kPtr in
                                syncTakeCString(qb_sync_pull_scope_json(oPtr, bPtr, dPtr, sPtr, cPtr, kPtr))
                            }
                        }
                    }
                }
            }
        }
        return try syncDecodeJSON(raw)
    }
}

extension QryBaseAppState {
    public var availableSyncVaults: [SyncVaultOption] {
        var list: [SyncVaultOption] = [
            SyncVaultOption(scope: "personal", scopeType: "personal", label: "Personal", badge: "Personal", role: "owner")
        ]
        for org in cloudOrganizations {
            list.append(SyncVaultOption(
                scope: org.sync_scope,
                scopeType: "org",
                label: "Org: \(org.name)",
                badge: org.name,
                role: org.role
            ))
        }
        for team in cloudTeams {
            let role = cloudSyncScopes.first(where: { $0.scope == team.syncScope })?.role ?? "editor"
            list.append(SyncVaultOption(
                scope: team.syncScope,
                scopeType: "team",
                label: "Team: \(team.name)",
                badge: team.name,
                role: role
            ))
        }
        return list
    }

    public func syncVaultDisplayLabel(for scope: String) -> String {
        if let found = availableSyncVaults.first(where: { $0.scope == scope }) {
            return found.label
        }
        if scope.hasPrefix("org:") { return "Organization" }
        if scope.hasPrefix("team:") { return "Team" }
        return "Personal"
    }

    public func hasVaultKey(for scope: String) -> Bool {
        guard let k = CloudSyncKeychain.load(account: CloudSyncKeychain.scopeKeyAccount(origin: cloudOrigin, scope: scope)) else {
            return false
        }
        return !k.isEmpty
    }

    private static let pendingOAuthVerifierKey = "qrybase.pendingOAuthVerifier"
    private static let pendingOAuthStateKey = "qrybase.pendingOAuthState"
    private static let pendingOAuthOriginKey = "qrybase.pendingOAuthOrigin"
    private static let oauthClientID = "qrybase-macos"
    private static let oauthRedirectURI = "dev.qrybase:/oauth/callback"

    private static func randomURLSafeBase64(byteCount: Int) -> String {
        var bytes = [UInt8](repeating: 0, count: byteCount)
        _ = SecRandomCopyBytes(kSecRandomDefault, byteCount, &bytes)
        return Data(bytes)
            .base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// Starts a 1-click browser OAuth 2.0 PKCE S256 sign-in flow (Google or Email/Passkey) against `cloudOrigin`.
    public func beginCloudOAuthSignIn(provider: String?) -> URL? {
        let verifier = Self.randomURLSafeBase64(byteCount: 32)
        let stateToken = Self.randomURLSafeBase64(byteCount: 24)
        let challengeData = Data(SHA256.hash(data: Data(verifier.utf8)))
        let challenge = challengeData
            .base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")

        let origin = cloudOrigin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        UserDefaults.standard.set(verifier, forKey: Self.pendingOAuthVerifierKey)
        UserDefaults.standard.set(stateToken, forKey: Self.pendingOAuthStateKey)
        UserDefaults.standard.set(origin, forKey: Self.pendingOAuthOriginKey)

        guard var comps = URLComponents(string: "\(origin)/oauth/authorize") else { return nil }
        var items = [
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "client_id", value: Self.oauthClientID),
            URLQueryItem(name: "redirect_uri", value: Self.oauthRedirectURI),
            URLQueryItem(name: "scope", value: "openid email offline_access app"),
            URLQueryItem(name: "state", value: stateToken),
            URLQueryItem(name: "code_challenge", value: challenge),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
        ]
        if let provider, !provider.isEmpty {
            items.append(URLQueryItem(name: "provider", value: provider))
        }
        comps.queryItems = items
        return comps.url
    }

    /// Completes the OAuth 2.0 PKCE S256 callback (`dev.qrybase:/oauth/callback?code=...&state=...`) by exchanging
    /// the authorization code for an access token and automatically registering this device.
    public func completeCloudOAuthCallbackAsync(code: String, stateParam: String?) async {
        let expectedState = UserDefaults.standard.string(forKey: Self.pendingOAuthStateKey)
        let verifier = UserDefaults.standard.string(forKey: Self.pendingOAuthVerifierKey) ?? ""
        let savedOrigin = UserDefaults.standard.string(forKey: Self.pendingOAuthOriginKey) ?? cloudOrigin
        UserDefaults.standard.removeObject(forKey: Self.pendingOAuthStateKey)
        UserDefaults.standard.removeObject(forKey: Self.pendingOAuthVerifierKey)
        UserDefaults.standard.removeObject(forKey: Self.pendingOAuthOriginKey)

        if let expectedState, !expectedState.isEmpty, stateParam != expectedState {
            setError("Sign-in state mismatch. Please try signing in again.")
            return
        }
        guard !verifier.isEmpty, let tokenURL = URL(string: "\(savedOrigin)/oauth/token") else {
            setError("Sign-in session expired. Please try again.")
            return
        }

        isSyncingCloud = true
        defer { isSyncingCloud = false }

        do {
            var req = URLRequest(url: tokenURL)
            req.httpMethod = "POST"
            req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
            var form = URLComponents()
            form.queryItems = [
                URLQueryItem(name: "grant_type", value: "authorization_code"),
                URLQueryItem(name: "client_id", value: Self.oauthClientID),
                URLQueryItem(name: "redirect_uri", value: Self.oauthRedirectURI),
                URLQueryItem(name: "code", value: code),
                URLQueryItem(name: "code_verifier", value: verifier),
            ]
            req.httpBody = form.percentEncodedQuery?.data(using: .utf8)

            let (data, resp) = try await URLSession.shared.data(for: req)
            let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
            guard (200 ..< 300).contains(status),
                  let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let accessToken = json["access_token"] as? String,
                  !accessToken.isEmpty else {
                let detail = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["detail"] as? String
                setError(detail ?? "Unable to complete sign-in (HTTP \(status)).")
                return
            }
            if savedOrigin != cloudOrigin {
                cloudOrigin = savedOrigin
                isSelfHosted = (savedOrigin != "https://api.qrybase.dev")
            }
            try await signInCloudWithTokenAsync(accessToken)
        } catch {
            setError("Sign-in failed: \(error.localizedDescription)")
        }
    }

    public var hasSavedCloudBearerToken: Bool {
        guard let tok = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: cloudOrigin)) else {
            return false
        }
        return !tok.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func ensureDeviceRegisteredForOrigin(_ origin: String, token: String, forceNewKeys: Bool = false) async throws -> String {
        if !forceNewKeys,
           let existing = CloudSyncKeychain.load(account: CloudSyncKeychain.dskAccount(origin: origin)),
           !existing.isEmpty
        {
            return existing
        }
        let generated = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncGenerateDeviceKeys()
        }.value
        let machineHash = "mac-\(generated.install_id)"
        let bodyObj: [String: Any] = [
            "machine_id_hash": machineHash,
            "install_id": generated.install_id,
            "platform": "macos",
            "name": Host.current().localizedName ?? "QryBase Mac",
            "app_version": QryBaseUpdater.currentAppVersion,
            "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
            "key_device_id": generated.key_device_id,
            "dsk_public_key": generated.dsk_public_b64url,
            "dek_public_key": generated.dek_public_b64url,
        ]
        let bodyData = try JSONSerialization.data(withJSONObject: bodyObj)
        let bodyJSON = String(data: bodyData, encoding: .utf8) ?? "{}"
        try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncRegisterDevice(origin: origin, bearer: token, bodyJSON: bodyJSON)
        }.value
        CloudSyncKeychain.save(generated.dsk_pkcs8_b64, account: CloudSyncKeychain.dskAccount(origin: origin))
        return generated.dsk_pkcs8_b64
    }

    /// Connect this native client to `cloudOrigin` with a bearer token (minted via Web Portal OAuth 2.0 PKCE),
    /// register its Ed25519 DSK key-device automatically, and fetch Organizations, Teams, Invitations & Scopes.
    public func signInCloudWithTokenAsync(_ rawToken: String) async throws {
        let token = rawToken.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else {
            throw CoreError(message: "Paste a valid access token from the QryBase Portal.")
        }
        let origin = cloudOrigin
        isSyncingCloud = true
        defer { isSyncingCloud = false }

        let dskB64 = try await ensureDeviceRegisteredForOrigin(origin, token: token, forceNewKeys: true)

        let ws = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncFetchWorkspace(origin: origin, bearer: token, dskPkcs8B64: dskB64)
        }.value

        CloudSyncKeychain.save(token, account: CloudSyncKeychain.bearerAccount(origin: origin))
        applyCloudWorkspace(ws)
        setStatus("Signed in as \(ws.me.email) · \(ws.organizations.count) org(s), \(ws.teams.count) team(s)")
    }

    private struct CachedCloudSessionMetadata: Codable {
        let origin: String
        let email: String
        let organizations: [CloudOrganization]
        let teams: [CloudTeam]
        let syncScopes: [CloudSyncScopeInfo]
    }

    private static let cachedCloudSessionDefaultsKey = "qrybase.cachedCloudSessionMeta"

    public func restoreCachedCloudSessionMetadata() {
        guard let data = UserDefaults.standard.data(forKey: Self.cachedCloudSessionDefaultsKey),
              let cached = try? JSONDecoder().decode(CachedCloudSessionMetadata.self, from: data),
              cached.origin == cloudOrigin,
              !cached.email.isEmpty else {
            return
        }
        cloudSignedIn = true
        accountEmail = cached.email
        cloudOrganizations = cached.organizations
        cloudTeams = cached.teams
        cloudSyncScopes = cached.syncScopes
        lastSyncMessage = "Connected · \(cached.organizations.count) org(s), \(cached.teams.count) team(s)"
    }

    private func saveCachedCloudSessionMetadata(origin: String, ws: CloudSyncWorkspace) {
        let payload = CachedCloudSessionMetadata(
            origin: origin,
            email: ws.me.email,
            organizations: ws.organizations,
            teams: ws.teams,
            syncScopes: ws.sync?.scopes ?? []
        )
        if let data = try? JSONEncoder().encode(payload) {
            UserDefaults.standard.set(data, forKey: Self.cachedCloudSessionDefaultsKey)
        }
    }

    private func clearCachedCloudSessionMetadata() {
        UserDefaults.standard.removeObject(forKey: Self.cachedCloudSessionDefaultsKey)
    }

    public func refreshCloudWorkspaceAsync() async {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)), !token.isEmpty else {
            cloudSignedIn = false
            accountEmail = nil
            clearCachedCloudSessionMetadata()
            return
        }
        let dsk = CloudSyncKeychain.load(account: CloudSyncKeychain.dskAccount(origin: origin)) ?? ""
        isSyncingCloud = true
        defer { isSyncingCloud = false }
        do {
            var ws = try await Task.detached(priority: .userInitiated) {
                try QryBaseCore.syncFetchWorkspace(origin: origin, bearer: token, dskPkcs8B64: dsk)
            }.value
            if ws.dpop_reauth_needed == true || dsk.isEmpty {
                if let newDsk = try? await ensureDeviceRegisteredForOrigin(origin, token: token, forceNewKeys: true),
                   let refreshed = try? await Task.detached(priority: .userInitiated, operation: {
                       try QryBaseCore.syncFetchWorkspace(origin: origin, bearer: token, dskPkcs8B64: newDsk)
                   }).value
                {
                    ws = refreshed
                }
            }
            applyCloudWorkspace(ws)
        } catch {
            let msg = error.localizedDescription.lowercased()
            if msg.contains("401") || msg.contains("unauthorized") || msg.contains("invalid_token") {
                signOutCloud()
                lastSyncMessage = "Session expired — please sign in again."
            } else {
                lastSyncMessage = "Offline · using cached vaults (\(error.localizedDescription))"
            }
        }
    }

    private func applyCloudWorkspace(_ ws: CloudSyncWorkspace) {
        cloudSignedIn = true
        accountEmail = ws.me.email
        cloudOrganizations = ws.organizations
        cloudTeams = ws.teams
        cloudIncomingInvitations = ws.invitations
        cloudSyncScopes = ws.sync?.scopes ?? []
        saveCachedCloudSessionMetadata(origin: cloudOrigin, ws: ws)
        lastSyncMessage = "Connected · \(ws.organizations.count) org(s), \(ws.teams.count) team(s), \(ws.invitations.count) invite(s)"
    }

    public func signOutCloud() {
        CloudSyncKeychain.delete(account: CloudSyncKeychain.bearerAccount(origin: cloudOrigin))
        clearCachedCloudSessionMetadata()
        cloudSignedIn = false
        accountEmail = nil
        cloudOrganizations = []
        cloudTeams = []
        cloudIncomingInvitations = []
        cloudSyncScopes = []
        selectedVaultFilter = "all"
        lastSyncMessage = "Signed out of cloud sync"
        setStatus("Signed out of cloud sync")
    }

    public func setVaultPassphraseAsync(scope: String, passphrase: String) async throws {
        let origin = cloudOrigin
        let keyB64 = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncDeriveScopeKey(origin: origin, scope: scope, passphrase: passphrase)
        }.value
        CloudSyncKeychain.save(keyB64, account: CloudSyncKeychain.scopeKeyAccount(origin: origin, scope: scope))
        lastSyncMessage = "Vault E2EE key unlocked for \(syncVaultDisplayLabel(for: scope))"
        setStatus(lastSyncMessage)
    }

    public func createOrganizationAsync(name: String, slug: String) async throws {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)) else {
            throw CoreError(message: "Sign in to QryBase Cloud or your self-hosted server first.")
        }
        isSyncingCloud = true
        defer { isSyncingCloud = false }
        let org = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncCreateOrganization(origin: origin, bearer: token, name: name, slug: slug)
        }.value
        await refreshCloudWorkspaceAsync()
        setStatus("Created organization \"\(org.name)\" (\(org.sync_scope))")
    }

    public func createTeamAsync(name: String, slug: String, orgId: String = "") async throws {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)) else {
            throw CoreError(message: "Sign in to QryBase Cloud or your self-hosted server first.")
        }
        isSyncingCloud = true
        defer { isSyncingCloud = false }
        let team = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncCreateTeam(origin: origin, bearer: token, name: name, slug: slug, orgId: orgId)
        }.value
        await refreshCloudWorkspaceAsync()
        setStatus("Created team \"\(team.name)\" (team:\(team.team_id))")
    }

    public func inviteMemberAsync(kind: String, targetId: String, email: String, role: String) async throws {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)) else {
            throw CoreError(message: "Sign in first.")
        }
        isSyncingCloud = true
        defer { isSyncingCloud = false }
        try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncInviteMember(origin: origin, bearer: token, kind: kind, targetId: targetId, email: email, role: role)
        }.value
        setStatus("Invited \(email) as \(role)")
    }

    public func respondInvitationAsync(kind: String, invitationId: String, action: String) async throws {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)) else {
            throw CoreError(message: "Sign in first.")
        }
        isSyncingCloud = true
        defer { isSyncingCloud = false }
        try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.syncRespondInvitation(origin: origin, bearer: token, kind: kind, invitationId: invitationId, action: action)
        }.value
        await refreshCloudWorkspaceAsync()
        setStatus(action == "accept" ? "Accepted invitation — shared sync vault unlocked!" : "Declined invitation")
    }

    /// Synchronize Personal, Organization (`org:<uuid>`), and Team (`team:<uuid>`) vaults off the UI thread.
    /// Seals passwords inside Suite `qb1` `secret_envelope` records before transmission and opens pulled envelopes locally.
    public func syncAllVaultsAsync() async {
        let origin = cloudOrigin
        guard let token = CloudSyncKeychain.load(account: CloudSyncKeychain.bearerAccount(origin: origin)), !token.isEmpty,
              let dsk = CloudSyncKeychain.load(account: CloudSyncKeychain.dskAccount(origin: origin)), !dsk.isEmpty else {
            lastSyncMessage = "Sign in via Account to enable E2EE sync"
            return
        }

        isSyncingCloud = true
        defer { isSyncingCloud = false }

        // 1. Refresh scopes first so epochs and newly joined org/team vaults are current.
        await refreshCloudWorkspaceAsync()
        let activeScopes = cloudSyncScopes.filter { $0.scope_type != "history" && !$0.stopped }
        if activeScopes.isEmpty {
            lastSyncMessage = "No active sync scopes found"
            return
        }

        var pulledCount = 0
        var pushedCount = 0
        var localConns = connections

        for scopeInfo in activeScopes {
            let scope = scopeInfo.scope
            let scopeKeyB64 = CloudSyncKeychain.load(account: CloudSyncKeychain.scopeKeyAccount(origin: origin, scope: scope)) ?? ""

            // Pull snapshot for this vault
            do {
                let pulled = try await Task.detached(priority: .userInitiated) {
                    try QryBaseCore.syncPullScope(
                        origin: origin,
                        bearer: token,
                        dskPkcs8B64: dsk,
                        scope: scope,
                        cursor: "",
                        scopeKeyB64: scopeKeyB64
                    )
                }.value

                let vaultLabel = syncVaultDisplayLabel(for: scope)
                for rec in pulled.changes where rec.kind == "connection" {
                    if rec.deleted {
                        localConns.removeAll(where: { $0.id == rec.record_id && $0.syncScope == scope })
                        continue
                    }
                    let f = rec.fields
                    let engRaw = f["engine"]?.stringValue ?? "postgres"
                    let engine = ConnectionEngine(rawValue: engRaw) ?? .postgres
                    let envRaw = f["environment"]?.stringValue ?? "local"
                    let env = ConnectionEnvironment(rawValue: envRaw) ?? .local
                    let host = f["host"]?.stringValue ?? "127.0.0.1"
                    let port = UInt16(f["port"]?.intValue ?? Int(engine.defaultPort))
                    let db = f["database"]?.stringValue ?? engine.defaultDatabase
                    let user = f["username"]?.stringValue ?? engine.defaultUsername
                    let name = f["name"]?.stringValue ?? engine.displayName
                    let tls = f["tls_mode"]?.stringValue ?? engine.defaultTlsMode
                    let safeMode = f["safe_mode"]?.stringValue ?? "alert"
                    let sasl = f["sasl_mechanism"]?.stringValue ?? "none"
                    let readOnly = f["read_only"]?.boolValue ?? false
                    let groupName = f["group_name"]?.stringValue ?? ""
                    let subtitle = engine.isFileBased ? db : "\(host):\(port) : \(db)"
                    let secretVer = pulled.secret_versions?[rec.record_id] ?? 0

                    let item = SavedConnectionItem(
                        id: rec.record_id,
                        name: name,
                        engine: engine,
                        environment: env,
                        subtitle: subtitle,
                        host: host,
                        port: port,
                        username: user,
                        database: db,
                        safeMode: safeMode,
                        tlsMode: tls,
                        saslMechanism: sasl,
                        readOnly: readOnly,
                        groupName: groupName,
                        syncScope: scope,
                        syncScopeLabel: vaultLabel,
                        syncVersion: rec.version,
                        syncSecretVersion: secretVer
                    )
                    if let idx = localConns.firstIndex(where: { $0.id == rec.record_id }) {
                        if rec.version >= localConns[idx].syncVersion {
                            localConns[idx] = item
                            pulledCount += 1
                        }
                    } else {
                        localConns.append(item)
                        pulledCount += 1
                    }
                    if let pw = pulled.decrypted_secrets?[rec.record_id], !pw.isEmpty {
                        ConnectionKeychain.save(password: pw, connectionID: rec.record_id)
                    }
                }
            } catch {
                lastSyncMessage = "Pull \(scope) failed: \(error.localizedDescription)"
            }

            // Push local connections assigned to this scope when role permits writing.
            guard scopeInfo.role.lowercased() != "viewer" else { continue }
            for idx in localConns.indices where localConns[idx].syncScope == scope {
                let conn = localConns[idx]
                // Never push in-memory demo connections unless user explicitly moved them to an org/team scope
                if conn.engine.isFileBased && conn.sqlitePath == ":memory:" && scope == "personal" { continue }
                let fieldsObj: [String: Any] = [
                    "name": conn.name,
                    "engine": conn.engine.rawValue,
                    "environment": conn.environment.rawValue,
                    "host": conn.host,
                    "port": Int(conn.port),
                    "username": conn.username,
                    "database": conn.database,
                    "tls_mode": conn.tlsMode,
                    "safe_mode": conn.safeMode,
                    "sasl_mechanism": conn.saslMechanism,
                    "read_only": conn.readOnly,
                    "group_name": conn.groupName,
                    "ssh_route": "",
                ]
                let pw = conn.savePasswordInKeychain ? (ConnectionKeychain.load(connectionID: conn.id) ?? "") : ""
                var reqObj: [String: Any] = [
                    "scope": scope,
                    "epoch": scopeInfo.epoch,
                    "connection_id": conn.id,
                    "base_version": conn.syncVersion,
                    "secret_base_version": conn.syncSecretVersion,
                    "fields": fieldsObj,
                ]
                if !pw.isEmpty && !scopeKeyB64.isEmpty {
                    reqObj["password"] = pw
                    reqObj["scope_key_b64"] = scopeKeyB64
                }
                guard let reqData = try? JSONSerialization.data(withJSONObject: reqObj),
                      let reqJSON = String(data: reqData, encoding: .utf8) else { continue }
                do {
                    let pushed = try await Task.detached(priority: .userInitiated) {
                        try QryBaseCore.syncPushConnection(
                            origin: origin,
                            bearer: token,
                            dskPkcs8B64: dsk,
                            reqJSON: reqJSON
                        )
                    }.value
                    for r in pushed.results where r.status == "applied" {
                        if r.kind == "connection", let v = r.version {
                            localConns[idx].syncVersion = v
                            pushedCount += 1
                        } else if r.kind == "secret_envelope", let v = r.version {
                            localConns[idx].syncSecretVersion = v
                        }
                    }
                } catch {
                    lastSyncMessage = "Push \(conn.name) failed: \(error.localizedDescription)"
                }
            }
        }

        connections = localConns
        persistConnections()
        lastSyncMessage = "Synced \(activeScopes.count) vault(s) · ↑\(pushedCount) ↓\(pulledCount)"
        setStatus(lastSyncMessage)
    }
}
