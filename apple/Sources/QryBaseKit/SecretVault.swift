import CQryBaseFFI
import Foundation
import Security

/// Self-contained AES-256-GCM local secret vault (`secrets.qbvault` + `0600` `vault.key`)
/// backed by `qb-storage` via `CQryBaseFFI`, eliminating Apple Keychain runtime dependency.
/// Also handles eager, verified one-time migration & removal of legacy `dev.qrybase.*` Apple Keychain entries.
public enum QryBaseSecretVault {
    public static let legacyServices: [(service: String, namespace: String)] = [
        ("dev.qrybase.connections", "connections"),
        ("dev.qrybase.ai", "ai"),
        ("dev.qrybase.cloudsync", "cloudsync"),
    ]

    private static let migrationLock = NSLock()
    private nonisolated(unsafe) static var hasRunStartupMigration = false

    private static func takeString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
        guard let ptr else { return "" }
        defer { qb_string_free(ptr) }
        return String(cString: ptr)
    }

    @discardableResult
    public static func save(
        _ value: String,
        namespace: String,
        account: String,
        vaultDir: String = ""
    ) -> Bool {
        let acct = account.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !acct.isEmpty else { return false }
        if value.isEmpty {
            delete(namespace: namespace, account: acct, vaultDir: vaultDir)
            return true
        }
        let raw = vaultDir.withCString { dPtr in
            namespace.withCString { nPtr in
                acct.withCString { aPtr in
                    value.withCString { vPtr in
                        takeString(qb_secret_set_json(dPtr, nPtr, aPtr, vPtr))
                    }
                }
            }
        }
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              (obj["ok"] as? Bool) == true else {
            return false
        }
        return true
    }

    public static func load(
        namespace: String,
        account: String,
        vaultDir: String = ""
    ) -> String? {
        let acct = account.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !acct.isEmpty else { return nil }
        let raw = vaultDir.withCString { dPtr in
            namespace.withCString { nPtr in
                acct.withCString { aPtr in
                    takeString(qb_secret_get_json(dPtr, nPtr, aPtr))
                }
            }
        }
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              (obj["found"] as? Bool) == true,
              let val = obj["value"] as? String else {
            return nil
        }
        return val
    }

    public static func delete(
        namespace: String,
        account: String,
        vaultDir: String = ""
    ) {
        let acct = account.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !acct.isEmpty else { return }
        _ = vaultDir.withCString { dPtr in
            namespace.withCString { nPtr in
                acct.withCString { aPtr in
                    takeString(qb_secret_delete_json(dPtr, nPtr, aPtr))
                }
            }
        }
    }

    public static func listAccounts(
        namespace: String,
        vaultDir: String = ""
    ) -> [String] {
        let raw = vaultDir.withCString { dPtr in
            namespace.withCString { nPtr in
                takeString(qb_secret_list_accounts_json(dPtr, nPtr))
            }
        }
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let accounts = obj["accounts"] as? [String] else {
            return []
        }
        return accounts
    }

    /// Removes a specific legacy Apple Keychain item (best-effort hygiene after migrating/deleting).
    public static func deleteLegacyAppleKeychainItem(service: String, account: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        _ = SecItemDelete(query as CFDictionary)
    }

    /// Reads a single legacy Apple Keychain item, persists & verifies it inside `secrets.qbvault`,
    /// and immediately purges the Apple Keychain copy once verified.
    public static func loadAndMigrateLegacyAppleKeychainItem(
        service: String,
        namespace: String,
        account: String,
        vaultDir: String = ""
    ) -> String? {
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
              let secret = String(data: data, encoding: .utf8),
              !secret.isEmpty else {
            return nil
        }
        if save(secret, namespace: namespace, account: account, vaultDir: vaultDir),
           load(namespace: namespace, account: account, vaultDir: vaultDir) == secret {
            deleteLegacyAppleKeychainItem(service: service, account: account)
        }
        return secret
    }

    /// Eagerly migrates ALL legacy `dev.qrybase.*` Apple Keychain entries into QryBase's own
    /// AES-256-GCM encrypted `secrets.qbvault`, verifying each entry before deleting it from
    /// Apple Keychain. Safe to invoke repeatedly; idempotent.
    @discardableResult
    public static func migrateAllLegacyAppleKeychainItems(
        vaultDir: String = "",
        force: Bool = false
    ) -> Int {
        migrationLock.lock()
        if !force && hasRunStartupMigration {
            migrationLock.unlock()
            return 0
        }
        hasRunStartupMigration = true
        migrationLock.unlock()

        var migratedCount = 0
        for (service, namespace) in legacyServices {
            let query: [String: Any] = [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
                kSecReturnAttributes as String: true,
                kSecReturnData as String: true,
                kSecMatchLimit as String: kSecMatchLimitAll,
            ]
            var result: AnyObject?
            let status = SecItemCopyMatching(query as CFDictionary, &result)
            guard status == errSecSuccess else { continue }
            let rows: [[String: Any]]
            if let list = result as? [[String: Any]] {
                rows = list
            } else if let single = result as? [String: Any] {
                rows = [single]
            } else {
                continue
            }

            for row in rows {
                guard let account = row[kSecAttrAccount as String] as? String,
                      !account.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                      let data = row[kSecValueData as String] as? Data,
                      let secret = String(data: data, encoding: .utf8) else {
                    continue
                }
                if secret.isEmpty {
                    deleteLegacyAppleKeychainItem(service: service, account: account)
                    continue
                }
                if let existing = load(namespace: namespace, account: account, vaultDir: vaultDir),
                   !existing.isEmpty {
                    // Already migrated into secrets.qbvault — purge redundant Apple Keychain copy.
                    deleteLegacyAppleKeychainItem(service: service, account: account)
                    migratedCount += 1
                    continue
                }
                if save(secret, namespace: namespace, account: account, vaultDir: vaultDir),
                   load(namespace: namespace, account: account, vaultDir: vaultDir) == secret {
                    deleteLegacyAppleKeychainItem(service: service, account: account)
                    migratedCount += 1
                }
            }
        }
        return migratedCount
    }
}
