import Darwin
import Foundation
import Security
import SwiftUI

private final class LockedStringCache: @unchecked Sendable {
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

public enum ConnectionKeychain {
    private static let legacyService = "dev.qrybase.connections"
    private static let namespace = "connections"
    // In-memory-only process cache so encrypted vault is not decrypted repeatedly during the same session.
    private static let sessionCache = LockedStringCache()

    public static func save(password: String, connectionID: String) {
        guard !password.isEmpty else {
            delete(connectionID: connectionID)
            return
        }
        if QryBaseSecretVault.save(password, namespace: namespace, account: connectionID) {
            sessionCache.set(password, forKey: connectionID)
            QryBaseSecretVault.deleteLegacyAppleKeychainItem(service: legacyService, account: connectionID)
        }
    }

    public static func load(connectionID: String) -> String? {
        if let cached = sessionCache.get(connectionID) {
            return cached
        }
        if let stored = QryBaseSecretVault.load(namespace: namespace, account: connectionID) {
            sessionCache.set(stored, forKey: connectionID)
            return stored
        }
        if let migrated = QryBaseSecretVault.loadAndMigrateLegacyAppleKeychainItem(
            service: legacyService,
            namespace: namespace,
            account: connectionID
        ) {
            sessionCache.set(migrated, forKey: connectionID)
            return migrated
        }
        return nil
    }

    public static func delete(connectionID: String) {
        sessionCache.remove(connectionID)
        QryBaseSecretVault.delete(namespace: namespace, account: connectionID)
        QryBaseSecretVault.deleteLegacyAppleKeychainItem(service: legacyService, account: connectionID)
    }
}

/// Self-contained AES-256-GCM vault storage for AI provider API keys and OAuth tokens (`secrets.qbvault`).
/// Zero Apple Keychain dependency; never writes secrets to JSON, UserDefaults, or logs.
public enum AiKeychain {
    private static let legacyService = "dev.qrybase.ai"
    private static let namespace = "ai"
    private static let sessionCache = LockedStringCache()

    public static func save(secret: String, account: String) {
        guard !secret.isEmpty else {
            delete(account: account)
            return
        }
        if QryBaseSecretVault.save(secret, namespace: namespace, account: account) {
            sessionCache.set(secret, forKey: account)
            QryBaseSecretVault.deleteLegacyAppleKeychainItem(service: legacyService, account: account)
        }
    }

    public static func load(account: String) -> String? {
        if let cached = sessionCache.get(account) {
            return cached
        }
        if let stored = QryBaseSecretVault.load(namespace: namespace, account: account) {
            sessionCache.set(stored, forKey: account)
            return stored
        }
        if let migrated = QryBaseSecretVault.loadAndMigrateLegacyAppleKeychainItem(
            service: legacyService,
            namespace: namespace,
            account: account
        ) {
            sessionCache.set(migrated, forKey: account)
            return migrated
        }
        return nil
    }

    public static func delete(account: String) {
        sessionCache.remove(account)
        QryBaseSecretVault.delete(namespace: namespace, account: account)
        QryBaseSecretVault.deleteLegacyAppleKeychainItem(service: legacyService, account: account)
    }
}

public enum EngineDriverFamily: String, Sendable {
    case postgres
    case mysql
    case sqlite
    case redis
    case kafka
    case pluginPending
}

public enum ConnectionEngine: String, Codable, CaseIterable, Sendable {
    case postgres
    case redshift
    case mysql
    case mariadb
    case mssql
    case cassandra
    case clickhouse
    case bigquery
    case dynamodb
    case athena
    case influxdb
    case elasticsearch
    case libsql
    case cloudflareD1
    case mongodb
    case snowflake
    case redis
    case kafka
    case sqlite
    case duckdb
    case oracle
    case cockroach
    case greenplum
    case vertica

    public var driverFamily: EngineDriverFamily {
        switch self {
        case .postgres, .redshift, .cockroach, .greenplum:
            return .postgres
        case .mysql, .mariadb:
            return .mysql
        case .sqlite, .libsql:
            return .sqlite
        case .redis:
            return .redis
        case .kafka:
            return .kafka
        default:
            return .pluginPending
        }
    }

    public var isNativeDriverBundled: Bool {
        driverFamily != .pluginPending
    }

    public var isFileBased: Bool {
        self == .sqlite || self == .duckdb
    }

    public var supportsCreateDatabase: Bool {
        driverFamily == .postgres || driverFamily == .mysql || driverFamily == .kafka
    }

    public var badge: String {
        switch self {
        case .postgres:      return "Pg"
        case .redshift:      return "Rs"
        case .mysql:         return "Ms"
        case .mariadb:       return "Ma"
        case .mssql:         return "Ss"
        case .cassandra:     return "Cs"
        case .clickhouse:    return "Ch"
        case .bigquery:      return "Bq"
        case .dynamodb:      return "Dn"
        case .athena:        return "At"
        case .influxdb:      return "In"
        case .elasticsearch: return "Es"
        case .libsql:        return "Ls"
        case .cloudflareD1:  return "D1"
        case .mongodb:       return "Mg"
        case .snowflake:     return "Nf"
        case .redis:         return "Re"
        case .kafka:         return "Kf"
        case .sqlite:        return "Sl"
        case .duckdb:        return "Du"
        case .oracle:        return "Oc"
        case .cockroach:     return "Cr"
        case .greenplum:     return "Gp"
        case .vertica:       return "Ve"
        }
    }

    public var displayName: String {
        switch self {
        case .postgres:      return "PostgreSQL"
        case .redshift:      return "Amazon Redshift"
        case .mysql:         return "MySQL"
        case .mariadb:       return "MariaDB & SingleStore"
        case .mssql:         return "Microsoft SQL Server"
        case .cassandra:     return "Cassandra"
        case .clickhouse:    return "ClickHouse"
        case .bigquery:      return "BigQuery"
        case .dynamodb:      return "DynamoDB (Beta)"
        case .athena:        return "Amazon Athena"
        case .influxdb:      return "InfluxDB"
        case .elasticsearch: return "Elasticsearch"
        case .libsql:        return "LibSQL"
        case .cloudflareD1:  return "Cloudflare D1"
        case .mongodb:       return "MongoDB"
        case .snowflake:     return "Snowflake"
        case .redis:         return "Redis"
        case .kafka:         return "Apache Kafka"
        case .sqlite:        return "SQLite"
        case .duckdb:        return "DuckDB"
        case .oracle:        return "Oracle"
        case .cockroach:     return "Cockroach"
        case .greenplum:     return "Greenplum"
        case .vertica:       return "Vertica"
        }
    }

    public var dialect: String {
        switch self {
        case .mysql, .mariadb:
            return "mysql"
        case .sqlite, .libsql, .cloudflareD1:
            return "sqlite"
        case .duckdb:
            return "duckdb"
        case .mssql:
            return "mssql"
        case .clickhouse:
            return "clickhouse"
        case .redis:
            return "redis"
        case .kafka:
            return "kafka"
        case .mongodb:
            return "mongodb"
        case .elasticsearch:
            return "elasticsearch"
        case .dynamodb:
            return "dynamodb"
        default:
            return "postgres"
        }
    }

    public var colorHex: UInt32 {
        switch self {
        case .postgres:      return 0x1E88E5
        case .redshift:      return 0x2B5EA7
        case .mysql:         return 0xF57C00
        case .mariadb:       return 0x2A9D8F
        case .mssql:         return 0x7A8B9A
        case .cassandra:     return 0x3B4252
        case .clickhouse:    return 0xD4AF17
        case .bigquery:      return 0x4285F4
        case .dynamodb:      return 0x2C5BB5
        case .athena:        return 0xEB7A1C
        case .influxdb:      return 0x1E1B5E
        case .elasticsearch: return 0x2BB5A8
        case .libsql:        return 0x38C698
        case .cloudflareD1:  return 0xF48120
        case .mongodb:       return 0x279A43
        case .snowflake:     return 0x29B5E8
        case .redis:         return 0xC62828
        case .kafka:         return 0x0EA5A4
        case .sqlite:        return 0x8E24AA
        case .duckdb:        return 0x111111
        case .oracle:        return 0xE51C23
        case .cockroach:     return 0x55B848
        case .greenplum:     return 0x7CB518
        case .vertica:       return 0x1A4EA2
        }
    }

    public var defaultPort: UInt16 {
        switch self {
        case .postgres, .greenplum: return 5432
        case .redshift:             return 5439
        case .cockroach:            return 26257
        case .mysql, .mariadb:      return 3306
        case .mssql:                return 1433
        case .cassandra:            return 9042
        case .clickhouse:           return 8443
        case .influxdb:             return 8086
        case .elasticsearch:        return 9200
        case .mongodb:              return 27017
        case .redis:                return 6379
        case .kafka:                return 9092
        case .oracle:               return 1521
        case .vertica:              return 5433
        case .sqlite, .duckdb:      return 0
        case .bigquery, .dynamodb, .athena, .libsql, .cloudflareD1, .snowflake:
            return 443
        }
    }

    public var defaultUsername: String {
        switch self {
        case .postgres, .greenplum: return "postgres"
        case .cockroach:            return "root"
        case .redshift:             return "awsuser"
        case .mysql, .mariadb:      return "root"
        case .mssql:                return "sa"
        case .oracle:               return "system"
        case .clickhouse:           return "default"
        case .vertica:              return "dbadmin"
        default:                    return ""
        }
    }

    public var defaultDatabase: String {
        switch self {
        case .postgres, .greenplum: return "postgres"
        case .cockroach:            return "defaultdb"
        case .redshift:             return "dev"
        case .mysql, .mariadb:      return ""
        case .mssql:                return "master"
        case .redis:                return "db0"
        case .kafka:                return "kafka"
        case .sqlite, .duckdb, .libsql:
            return "main"
        default:
            return "default"
        }
    }

    public var defaultTlsMode: String {
        switch self {
        case .sqlite, .duckdb, .redis:
            return "disable"
        case .redshift, .cockroach, .bigquery, .dynamodb, .athena, .cloudflareD1, .snowflake:
            return "require"
        default:
            return "prefer"
        }
    }
}

public struct SavedConnectionItem: Identifiable, Hashable, Codable, Sendable {
    public let id: String
    public var name: String
    public var engine: ConnectionEngine
    public var engineBadge: String
    public var engineColorHex: UInt32
    public var dialect: String
    public var environment: ConnectionEnvironment
    public var subtitle: String
    public var host: String
    public var port: UInt16
    public var username: String
    public var database: String
    public var sqlitePath: String?
    public var safeMode: String
    public var tlsMode: String
    public var tlsCaPath: String?
    public var saslMechanism: String
    public var savePasswordInKeychain: Bool
    public var promptPasswordOnConnect: Bool
    public var readOnly: Bool
    public var startupSql: String
    public var preConnectScript: String
    public var postDisconnectScript: String
    public var preConnectTimeoutSeconds: Int
    public var allowAiSchema: Bool
    public var allowMcpReadOnly: Bool
    public var connectTimeoutSeconds: Int
    public var sshEnabled: Bool
    public var sshHost: String
    public var sshPort: UInt16
    public var sshUser: String
    public var sshKeyPath: String
    public var groupName: String
    public var syncScope: String
    public var syncScopeLabel: String
    public var syncVersion: Int64
    public var syncSecretVersion: Int64

    public var engineColor: Color { Color(hex: engineColorHex) }

    /// Authoritative syntax-highlighting dialect (upgrades legacy saved Redis/NoSQL entries cleanly).
    public var syntaxDialect: String {
        switch engine {
        case .redis, .kafka, .mongodb, .elasticsearch, .dynamodb:
            return engine.dialect
        default:
            return dialect.isEmpty ? engine.dialect : dialect
        }
    }

    public init(
        id: String = UUID().uuidString,
        name: String,
        engine: ConnectionEngine = .sqlite,
        engineBadge: String? = nil,
        engineColorHex: UInt32? = nil,
        dialect: String? = nil,
        environment: ConnectionEnvironment,
        subtitle: String,
        host: String = "127.0.0.1",
        port: UInt16 = 5432,
        username: String = "postgres",
        database: String = "billing",
        sqlitePath: String? = nil,
        safeMode: String = "alert",
        tlsMode: String? = nil,
        tlsCaPath: String? = nil,
        saslMechanism: String = "none",
        savePasswordInKeychain: Bool = true,
        promptPasswordOnConnect: Bool = false,
        readOnly: Bool = false,
        startupSql: String = "",
        preConnectScript: String = "",
        postDisconnectScript: String = "",
        preConnectTimeoutSeconds: Int = 30,
        allowAiSchema: Bool = true,
        allowMcpReadOnly: Bool = true,
        connectTimeoutSeconds: Int = 10,
        sshEnabled: Bool = false,
        sshHost: String = "",
        sshPort: UInt16 = 22,
        sshUser: String = "",
        sshKeyPath: String = "",
        groupName: String = "",
        syncScope: String = "personal",
        syncScopeLabel: String = "Personal",
        syncVersion: Int64 = 0,
        syncSecretVersion: Int64 = 0
    ) {
        self.id = id
        self.name = name
        self.engine = engine
        self.engineBadge = engineBadge ?? engine.badge
        self.engineColorHex = engineColorHex ?? engine.colorHex
        self.dialect = dialect ?? engine.dialect
        self.environment = environment
        self.subtitle = subtitle
        self.host = host
        self.port = port
        self.username = username
        self.database = database
        self.sqlitePath = sqlitePath
        self.safeMode = safeMode
        self.tlsMode = tlsMode ?? engine.defaultTlsMode
        self.tlsCaPath = tlsCaPath
        self.saslMechanism = saslMechanism
        self.savePasswordInKeychain = savePasswordInKeychain
        self.promptPasswordOnConnect = promptPasswordOnConnect
        self.readOnly = readOnly
        self.startupSql = startupSql
        self.preConnectScript = preConnectScript
        self.postDisconnectScript = postDisconnectScript
        self.preConnectTimeoutSeconds = max(1, min(preConnectTimeoutSeconds, 300))
        self.allowAiSchema = allowAiSchema
        self.allowMcpReadOnly = allowMcpReadOnly
        self.connectTimeoutSeconds = connectTimeoutSeconds
        self.sshEnabled = sshEnabled
        self.sshHost = sshHost
        self.sshPort = sshPort
        self.sshUser = sshUser
        self.sshKeyPath = sshKeyPath
        self.groupName = groupName
        self.syncScope = syncScope
        self.syncScopeLabel = syncScopeLabel
        self.syncVersion = syncVersion
        self.syncSecretVersion = syncSecretVersion
    }

    private enum CodingKeys: String, CodingKey {
        case id, name, engine, engineBadge, engineColorHex, dialect, environment, subtitle
        case host, port, username, database, sqlitePath, safeMode, tlsMode, tlsCaPath, saslMechanism
        case savePasswordInKeychain, promptPasswordOnConnect, readOnly, startupSql, preConnectScript, postDisconnectScript, preConnectTimeoutSeconds, allowAiSchema, allowMcpReadOnly
        case connectTimeoutSeconds, sshEnabled, sshHost, sshPort, sshUser, sshKeyPath, groupName
        case syncScope, syncScopeLabel, syncVersion, syncSecretVersion
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.engine = try c.decode(ConnectionEngine.self, forKey: .engine)
        self.engineBadge = try c.decode(String.self, forKey: .engineBadge)
        self.engineColorHex = try c.decode(UInt32.self, forKey: .engineColorHex)
        self.dialect = try c.decode(String.self, forKey: .dialect)
        self.environment = try c.decode(ConnectionEnvironment.self, forKey: .environment)
        self.subtitle = try c.decode(String.self, forKey: .subtitle)
        self.host = try c.decode(String.self, forKey: .host)
        self.port = try c.decode(UInt16.self, forKey: .port)
        self.username = try c.decode(String.self, forKey: .username)
        self.database = try c.decode(String.self, forKey: .database)
        self.sqlitePath = try c.decodeIfPresent(String.self, forKey: .sqlitePath)
        self.safeMode = try c.decode(String.self, forKey: .safeMode)
        self.tlsMode = try c.decodeIfPresent(String.self, forKey: .tlsMode) ?? self.engine.defaultTlsMode
        self.tlsCaPath = try c.decodeIfPresent(String.self, forKey: .tlsCaPath)
        self.saslMechanism = try c.decodeIfPresent(String.self, forKey: .saslMechanism) ?? "none"
        self.savePasswordInKeychain = try c.decodeIfPresent(Bool.self, forKey: .savePasswordInKeychain) ?? true
        self.promptPasswordOnConnect = try c.decodeIfPresent(Bool.self, forKey: .promptPasswordOnConnect) ?? false
        self.readOnly = try c.decodeIfPresent(Bool.self, forKey: .readOnly) ?? false
        self.startupSql = try c.decodeIfPresent(String.self, forKey: .startupSql) ?? ""
        self.preConnectScript = try c.decodeIfPresent(String.self, forKey: .preConnectScript) ?? ""
        self.postDisconnectScript = try c.decodeIfPresent(String.self, forKey: .postDisconnectScript) ?? ""
        self.preConnectTimeoutSeconds = max(1, min(try c.decodeIfPresent(Int.self, forKey: .preConnectTimeoutSeconds) ?? 30, 300))
        self.allowAiSchema = try c.decodeIfPresent(Bool.self, forKey: .allowAiSchema) ?? true
        self.allowMcpReadOnly = try c.decodeIfPresent(Bool.self, forKey: .allowMcpReadOnly) ?? true
        self.connectTimeoutSeconds = try c.decodeIfPresent(Int.self, forKey: .connectTimeoutSeconds) ?? 10
        self.sshEnabled = try c.decodeIfPresent(Bool.self, forKey: .sshEnabled) ?? false
        self.sshHost = try c.decodeIfPresent(String.self, forKey: .sshHost) ?? ""
        self.sshPort = try c.decodeIfPresent(UInt16.self, forKey: .sshPort) ?? 22
        self.sshUser = try c.decodeIfPresent(String.self, forKey: .sshUser) ?? ""
        self.sshKeyPath = try c.decodeIfPresent(String.self, forKey: .sshKeyPath) ?? ""
        self.groupName = try c.decodeIfPresent(String.self, forKey: .groupName) ?? ""
        self.syncScope = try c.decodeIfPresent(String.self, forKey: .syncScope) ?? "personal"
        self.syncScopeLabel = try c.decodeIfPresent(String.self, forKey: .syncScopeLabel) ?? "Personal"
        self.syncVersion = try c.decodeIfPresent(Int64.self, forKey: .syncVersion) ?? 0
        self.syncSecretVersion = try c.decodeIfPresent(Int64.self, forKey: .syncSecretVersion) ?? 0
    }
}

public enum PendingDeepLinkAction: Equatable, Sendable {
    case share(token: String, origin: String?)
    case connect(url: String, preview: SavedConnectionItem)
}

public struct SavedQueryItem: Identifiable, Codable, Hashable, Sendable {
    public let id: String
    public var title: String
    public var sql: String

    public init(id: String = UUID().uuidString, title: String, sql: String) {
        self.id = id
        self.title = title
        self.sql = sql
    }
}

public enum WorkspaceTabKind: Equatable, Sendable {
    case tableData(schema: String, table: String)
    case sqlEditor
}

public enum BottomTableMode: String, CaseIterable, Sendable {
    case data = "Data"
    case structure = "Structure"
    case index = "Index"
}

public enum LeftSidebarTab: String, CaseIterable, Sendable {
    case items = "Items"
    case queries = "Queries"
    case history = "History"
}

public enum RightInspectorTab: String, CaseIterable, Sendable {
    case details = "Details"
    case assistant = "Assistant"
}

public enum FilterOperatorChoice: String, CaseIterable, Sendable {
    case contains = "contains"
    case eq = "eq"
    case notEq = "not_eq"
    case gt = "gt"
    case lt = "lt"
    case isNull = "is_null"
    case isNotNull = "is_not_null"

    public var label: String {
        switch self {
        case .contains:  return "CONTAINS"
        case .eq:        return "="
        case .notEq:     return "!="
        case .gt:        return ">"
        case .lt:        return "<"
        case .isNull:    return "IS NULL"
        case .isNotNull: return "IS NOT NULL"
        }
    }

    public var needsValue: Bool {
        self != .isNull && self != .isNotNull
    }
}

public enum SafeModeChoice: String, CaseIterable, Sendable {
    case off = "off"
    case alert = "alert"
    case guarded = "guarded"

    public var label: String {
        switch self {
        case .off:     return "Off"
        case .alert:   return "Alert"
        case .guarded: return "Guarded"
        }
    }
}

public enum AiProviderChoice: String, CaseIterable, Codable, Sendable {
    case qryBaseFree = "QryBase Free AI (Cloudflare)"
    case openAI = "OpenAI"
    case gemini = "Google Gemini"
    case anthropic = "Claude (Anthropic)"
    case cloudflare = "Cloudflare Workers AI"
    case ollama = "Ollama (Local)"
    case openAICompatible = "OpenAI-Compatible"
    case localOffline = "Local Schema Helper"

    public var storageKey: String {
        switch self {
        case .qryBaseFree: return "qrybase_free"
        case .openAI: return "openai"
        case .gemini: return "gemini"
        case .anthropic: return "anthropic"
        case .cloudflare: return "cloudflare"
        case .ollama: return "ollama"
        case .openAICompatible: return "openai_compatible"
        case .localOffline: return "local_offline"
        }
    }

    public static func fromStorageKey(_ key: String) -> AiProviderChoice? {
        allCases.first { $0.storageKey == key }
    }

    public var rustKind: String? {
        switch self {
        case .qryBaseFree: return "qrybase_free"
        case .openAI: return "openai"
        case .gemini: return "gemini"
        case .anthropic: return "anthropic"
        case .cloudflare: return "cloudflare"
        case .ollama: return "ollama"
        case .openAICompatible: return "openai_compatible"
        case .localOffline: return nil
        }
    }

    public var shortName: String {
        switch self {
        case .qryBaseFree: return "Free AI (CF)"
        case .openAI: return "OpenAI"
        case .gemini: return "Gemini"
        case .anthropic: return "Claude"
        case .cloudflare: return "Cloudflare AI"
        case .ollama: return "Ollama"
        case .openAICompatible: return "Custom API"
        case .localOffline: return "Offline"
        }
    }

    public var iconName: String {
        switch self {
        case .qryBaseFree: return "sparkles.rectangle.stack"
        case .openAI: return "sparkles"
        case .gemini: return "wand.and.stars"
        case .anthropic: return "brain.head.profile"
        case .cloudflare: return "cloud"
        case .ollama: return "desktopcomputer"
        case .openAICompatible: return "network"
        case .localOffline: return "bolt.horizontal.circle"
        }
    }

    /// Anthropic strictly disallows third-party OAuth/subscription login (risk of account ban).
    /// OpenAI ("Sign in with ChatGPT") and Google Gemini (Google Cloud / AI Studio OAuth) support official PKCE.
    public var supportsOAuth: Bool {
        self == .openAI || self == .gemini
    }

    public var requiresCredential: Bool {
        self == .openAI || self == .gemini || self == .anthropic || self == .cloudflare
    }

    public var defaultModel: String {
        switch self {
        case .qryBaseFree: return "@cf/qwen/qwen2.5-coder-32b-instruct"
        case .openAI: return "gpt-4.1-mini"
        case .gemini: return "gemini-2.5-flash"
        case .anthropic: return "claude-sonnet-4-6"
        case .cloudflare: return "@cf/qwen/qwen2.5-coder-32b-instruct"
        case .ollama: return "qwen2.5-coder:7b"
        case .openAICompatible: return "openai/gpt-4.1-mini"
        case .localOffline: return "schema-local"
        }
    }

    public var presetModels: [String] {
        switch self {
        case .qryBaseFree:
            return [
                "@cf/qwen/qwen2.5-coder-32b-instruct",
                "@cf/meta/llama-4-scout-17b-16e-instruct",
                "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
                "@cf/deepseek-ai/deepseek-r1-distill-qwen-32b",
            ]
        case .openAI:
            return ["gpt-4.1-mini", "gpt-4.1", "gpt-5", "gpt-5-mini", "o4-mini"]
        case .gemini:
            return ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"]
        case .anthropic:
            return ["claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5"]
        case .cloudflare:
            return [
                "@cf/qwen/qwen2.5-coder-32b-instruct",
                "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
                "@cf/meta/llama-4-scout-17b-16e-instruct",
                "@cf/deepseek-ai/deepseek-r1-distill-qwen-32b",
                "@cf/openai/gpt-oss-120b",
                "@cf/openai/gpt-oss-20b",
                "@cf/meta/llama-3.1-8b-instruct-fast",
            ]
        case .ollama:
            return ["qwen2.5-coder:7b", "qwen2.5-coder:14b", "llama3.2", "deepseek-r1:8b"]
        case .openAICompatible:
            return ["openai/gpt-4.1-mini", "anthropic/claude-sonnet-4-6", "google/gemini-2.5-flash", "deepseek/deepseek-chat"]
        case .localOffline:
            return ["schema-local"]
        }
    }

    public var defaultBaseURL: String {
        switch self {
        case .qryBaseFree: return "https://api.qrybase.dev"
        case .openAI: return "https://api.openai.com"
        case .gemini: return "https://generativelanguage.googleapis.com"
        case .anthropic: return "https://api.anthropic.com"
        case .cloudflare: return "https://api.cloudflare.com/client/v4"
        case .ollama: return "http://127.0.0.1:11434"
        case .openAICompatible: return "https://openrouter.ai/api/v1"
        case .localOffline: return ""
        }
    }

    public var apiKeyPortalURL: String? {
        switch self {
        case .qryBaseFree: return "https://dash.cloudflare.com/?to=/:account/ai/workers-ai"
        case .openAI: return "https://platform.openai.com/api-keys"
        case .gemini: return "https://aistudio.google.com/apikey"
        case .anthropic: return "https://console.anthropic.com/settings/keys"
        case .cloudflare: return "https://dash.cloudflare.com/?to=/:account/ai/workers-ai"
        case .openAICompatible: return "https://openrouter.ai/keys"
        case .ollama, .localOffline: return nil
        }
    }

    public var oauthConsoleURL: String? {
        switch self {
        case .openAI: return "https://platform.openai.com/settings/organization/oauth"
        case .gemini: return "https://console.cloud.google.com/apis/credentials"
        default: return nil
        }
    }
}

public enum AiAuthModeChoice: String, CaseIterable, Codable, Sendable {
    case apiKey = "API Key"
    case oauth = "Account Login"

    public var rustValue: String {
        switch self {
        case .apiKey: return "api_key"
        case .oauth: return "oauth_bearer"
        }
    }
}

/// Non-secret AI provider configuration persisted to `ai_settings.json` (mode 0600).
/// API keys, OAuth access/refresh tokens, and client secrets live strictly in `AiKeychain`.
public struct AiProviderSettings: Codable, Equatable, Sendable {
    public var model: String
    public var baseURL: String
    public var authMode: AiAuthModeChoice
    public var oauthClientID: String
    public var googleProjectID: String
    public var cloudflareAccountID: String
    public var oauthEmail: String?
    public var oauthExpiresAtUnix: UInt64?

    public init(
        model: String,
        baseURL: String,
        authMode: AiAuthModeChoice = .apiKey,
        oauthClientID: String = "",
        googleProjectID: String = "",
        cloudflareAccountID: String = "",
        oauthEmail: String? = nil,
        oauthExpiresAtUnix: UInt64? = nil
    ) {
        self.model = model
        self.baseURL = baseURL
        self.authMode = authMode
        self.oauthClientID = oauthClientID
        self.googleProjectID = googleProjectID
        self.cloudflareAccountID = cloudflareAccountID
        self.oauthEmail = oauthEmail
        self.oauthExpiresAtUnix = oauthExpiresAtUnix
    }

    private enum CodingKeys: String, CodingKey {
        case model, baseURL, authMode, oauthClientID, googleProjectID, cloudflareAccountID, oauthEmail, oauthExpiresAtUnix
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.model = try c.decode(String.self, forKey: .model)
        self.baseURL = try c.decode(String.self, forKey: .baseURL)
        self.authMode = try c.decodeIfPresent(AiAuthModeChoice.self, forKey: .authMode) ?? .apiKey
        self.oauthClientID = try c.decodeIfPresent(String.self, forKey: .oauthClientID) ?? ""
        self.googleProjectID = try c.decodeIfPresent(String.self, forKey: .googleProjectID) ?? ""
        self.cloudflareAccountID = try c.decodeIfPresent(String.self, forKey: .cloudflareAccountID) ?? ""
        self.oauthEmail = try c.decodeIfPresent(String.self, forKey: .oauthEmail)
        self.oauthExpiresAtUnix = try c.decodeIfPresent(UInt64.self, forKey: .oauthExpiresAtUnix)
    }

    public static func defaults(for provider: AiProviderChoice) -> AiProviderSettings {
        AiProviderSettings(
            model: provider.defaultModel,
            baseURL: provider.defaultBaseURL,
            authMode: .apiKey
        )
    }
}

private struct PersistedAiConfig: Codable, Sendable {
    var activeProvider: String
    var privacy: String
    var providers: [String: AiProviderSettings]
}

public enum AiPrivacyChoice: String, CaseIterable, Sendable {
    case never = "Never"
    case ask = "Ask"
    case schemaOnly = "Schema Only"

    public var rustPolicy: String {
        switch self {
        case .never: return "never"
        case .ask: return "ask"
        case .schemaOnly: return "always"
        }
    }

    public var storageKey: String {
        switch self {
        case .never: return "never"
        case .ask: return "ask"
        case .schemaOnly: return "schema_only"
        }
    }

    public static func fromStorageKey(_ key: String) -> AiPrivacyChoice {
        switch key {
        case "never": return .never
        case "ask": return .ask
        default: return .schemaOnly
        }
    }
}

public enum SqlAiVerificationStatus: Equatable, Sendable {
    case none
    case verifying
    case verified(engineLabel: String, detail: String, repaired: Bool)
    case syntaxChecked(detail: String)
    case failed(message: String)
}

public struct WorkspaceTab: Identifiable, Sendable {
    public let id = UUID()
    public var title: String
    public var kind: WorkspaceTabKind
}

public struct StagedCellKey: Hashable, Sendable {
    public let rowIndex: Int
    public let colName: String

    public init(rowIndex: Int, colName: String) {
        self.rowIndex = rowIndex
        self.colName = colName
    }
}

@MainActor
public final class QryBaseAppState: ObservableObject {
    // Theme (pure-neutral Dark & Light — persisted to UserDefaults so launch never flashes wrong theme)
    @Published public var isDarkMode: Bool = true {
        didSet {
            if persistenceEnabled {
                UserDefaults.standard.set(isDarkMode, forKey: "qrybase.isDarkMode")
            }
        }
    }
    public var theme: QryBaseTheme { isDarkMode ? .dark : .light }

    // Runtime Cloud / Self-Host Server Switcher (AGENTS.md §5)
    @Published public var cloudOrigin: String = "https://api.qrybase.dev" {
        didSet {
            if persistenceEnabled {
                UserDefaults.standard.set(cloudOrigin, forKey: "qrybase.cloudOrigin")
            }
        }
    }
    @Published public var isSelfHosted: Bool = false
    @Published public var accountEmail: String? = nil

    // Personal, Organization (`org:<uuid>`) & Team (`team:<uuid>`) E2EE Cloud Sync state
    @Published public var cloudSignedIn: Bool = false
    @Published public var isSyncingCloud: Bool = false
    @Published public var lastSyncMessage: String = ""
    @Published public var cloudOrganizations: [CloudOrganization] = []
    @Published public var cloudTeams: [CloudTeam] = []
    @Published public var cloudIncomingInvitations: [CloudIncomingInvitation] = []
    @Published public var cloudSyncScopes: [CloudSyncScopeInfo] = []
    @Published public var selectedVaultFilter: String = "all"

    // Saved connections & groups (non-secret metadata persisted locally; zero plaintext passwords)
    @Published public var connections: [SavedConnectionItem] = []
    @Published public var connectionGroups: [String] = []

    // Active Workspace State
    @Published public var activeConnection: SavedConnectionItem?
    @Published public var sessionHandle: UInt64 = 0 {
        didSet { rawSessionHandle = sessionHandle }
    }
    @Published public var serverVersion: String = ""
    @Published public var sessionTlsActive: Bool = false
    @Published public var databases: [String] = []
    @Published public var databasesLoaded: Bool = false
    @Published public var isLoadingDatabases: Bool = false
    @Published public var activeDatabase: String = "main"
    @Published public var schemas: [String] = []
    @Published public var activeSchema: String = "public"
    @Published public var schema: CoreSchemaInfo?
    @Published public var expandedTables: Set<String> = ["orders"]
    @Published public var activeTable: String? = nil
    @Published public var activeTableSchema: String = ""

    @Published public var showLeftSidebar: Bool = true
    @Published public var showRightInspector: Bool = true
    @Published public var leftTab: LeftSidebarTab = .items
    @Published public var rightTab: RightInspectorTab = .details
    @Published public var bottomMode: BottomTableMode = .data

    // Filter Bar, Sorting, Pagination & Column Visibility
    @Published public var showFilterBar: Bool = false
    @Published public var filterColumn: String = ""
    @Published public var filterOp: FilterOperatorChoice = .contains
    @Published public var filterValue: String = ""
    @Published public private(set) var hasAppliedFilter: Bool = false
    @Published public var sortColumn: String? = nil
    @Published public var sortDescending: Bool = false
    @Published public var pageSize: Int = 100
    @Published public var pageOffset: Int = 0
    @Published public var hiddenColumns: Set<String> = []
    @Published public var sqlRowLimit: Int = 500 // 0 = No limit

    @Published public var tabs: [WorkspaceTab] = []
    @Published public var activeTabID: UUID?

    // Grid Result & Staged Diffs (backed by Rust PendingChangeLedger)
    @Published public var currentColumns: [CoreColumnMeta] = []
    @Published public var currentRows: [[CoreViewportCell]] = []
    @Published public var selectedRowIndex: Int?
    @Published public var lastExecutionMs: UInt64 = 0
    @Published public var lastResultHandle: UInt64 = 0 {
        didSet { rawResultHandle = lastResultHandle }
    }
    // Isolated SQL Editor Result Buffer (never cross-contaminates table data tabs)
    @Published public var sqlColumns: [CoreColumnMeta] = []
    @Published public var sqlRows: [[CoreViewportCell]] = []
    @Published public var sqlSelectedRowIndex: Int?
    @Published public var sqlExecutionMs: UInt64 = 0
    @Published public var sqlResultHandle: UInt64 = 0 {
        didSet { rawSqlResultHandle = sqlResultHandle }
    }
    public var activeIsSqlTab: Bool {
        if let tab = tabs.first(where: { $0.id == activeTabID }), case .sqlEditor = tab.kind {
            return true
        }
        return false
    }
    @Published public var pendingCount: Int = 0
    @Published public var canUndo: Bool = false
    @Published public var canRedo: Bool = false
    @Published public var stagedCells: [StagedCellKey: String] = [:]
    @Published public var stagedNullCells: Set<StagedCellKey> = []
    @Published public var deletedRowIndices: Set<Int> = []
    @Published public var stagedInsertedRows: [CoreStagedInsertEntry] = []

    // SQL Editor, Saved Queries, History & Assistant
    @Published public var sqlText: String = """
    SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue
    FROM users u
    JOIN orders o ON o.customer_id = u.id
    WHERE o.status = 'paid'
    GROUP BY u.email
    ORDER BY revenue DESC;
    """
    @Published public var savedQueries: [SavedQueryItem] = [
        SavedQueryItem(
            title: "Revenue by Customer",
            sql: """
            SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue
            FROM users u
            JOIN orders o ON o.customer_id = u.id
            WHERE o.status = 'paid'
            GROUP BY u.email
            ORDER BY revenue DESC;
            """
        ),
        SavedQueryItem(
            title: "Unverified / Pending Users",
            sql: "SELECT id, name, email, status FROM users WHERE verified_at IS NULL ORDER BY name;"
        ),
    ]
    @Published public var queryHistory: [String] = []
    @Published public var statusMessage: String = ""
    @Published public var isErrorStatus: Bool = false

    // Subtle background activity indicator state (zero UI-thread network blocking)
    @Published public private(set) var activeBackgroundOps: Int = 0
    @Published public private(set) var backgroundActivityLabel: String = ""
    public var isBusy: Bool { activeBackgroundOps > 0 }

    // Assistant State (live BYOK + OAuth PKCE + QryBase Free Cloudflare AI + offline fallback)
    @Published public var aiProvider: AiProviderChoice = .qryBaseFree {
        didSet {
            if !isLoadingAiConfig { persistAiSettings() }
        }
    }
    @Published public var aiPrivacy: AiPrivacyChoice = .schemaOnly {
        didSet {
            if !isLoadingAiConfig { persistAiSettings() }
        }
    }
    @Published public var aiSettingsByProvider: [String: AiProviderSettings] = [:]
    @Published public var aiSessionApproved: Bool = false
    @Published public var aiPrompt: String = ""
    @Published public var aiResponse: String = ""
    @Published public var aiExtractedSQL: String = ""
    @Published public var aiResponseIsSQL: Bool = false
    @Published public var aiIsLoading: Bool = false
    @Published public var aiErrorMessage: String = ""
    @Published public var aiUsageSummary: String = ""

    // Inline SQL Query Editor AI Composer + Selection Context + Verification State
    @Published public var showInlineAiBar: Bool = true
    @Published public var inlineAiPrompt: String = ""
    @Published public var inlineAiSelectionRange: NSRange = NSRange(location: 0, length: 0)
    @Published public var inlineAiUseSelection: Bool = true
    @Published public var inlineAiIsLoading: Bool = false
    @Published public var inlineAiCandidateSQL: String = ""
    @Published public var inlineAiExplanation: String = ""
    @Published public var inlineAiError: String = ""
    @Published public var inlineAiUsageNote: String = ""
    @Published public var inlineAiVerification: SqlAiVerificationStatus = .none
    @Published public var inlineAiTargetRange: NSRange? = nil
    @Published public var inlineAiWasSelectionEdit: Bool = false
    @Published public var inlineAiNeedsConfigPrompt: Bool = false
    @Published public var inlineAiDailyRemaining: Int? = nil
    @Published public var inlineAiDailyLimit: Int? = nil
    private var inlineAiGeneration: UInt64 = 0

    // Modals & Safe Mode Gates
    @Published public var showAiSettingsModal: Bool = false
    @Published public var showUpdateModal: Bool = false
    @Published public var autoCheckUpdates: Bool = true {
        didSet {
            if persistenceEnabled {
                UserDefaults.standard.set(autoCheckUpdates, forKey: "qrybase.autoCheckUpdates")
            }
        }
    }
    @Published public var updateStatus: OtaUpdateStatus = .idle
    @Published public private(set) var isCheckingForUpdates: Bool = false
    @Published public var availableUpdate: OtaUpdateCheckResponse? = nil
    @Published public var availableUpdateSignatureVerified: Bool = false
    @Published public var showOpenDatabaseModal: Bool = false
    @Published public var showNewDatabaseModal: Bool = false
    @Published public var showOpenAnythingModal: Bool = false
    @Published public var showCommitPreviewModal: Bool = false
    @Published public var showSelfHostModal: Bool = false
    @Published public var showEnginePickerModal: Bool = false
    @Published public var showNewGroupModal: Bool = false
    @Published public var pendingNewConnectionEngine: ConnectionEngine = .postgres
    @Published public var showCreateConnectionModal: Bool = false
    @Published public var editingConnection: SavedConnectionItem? = nil
    @Published public var showConnectionDetailsModal: Bool = false
    @Published public var inspectingConnection: SavedConnectionItem? = nil
    @Published public var showImportModal: Bool = false
    @Published public var showInsertRowModal: Bool = false
    @Published public var showRawSQLSafeModeModal: Bool = false
    @Published public var showPasswordPromptModal: Bool = false
    @Published public var showDeepLinkApprovalModal: Bool = false
    @Published public var pendingDeepLink: PendingDeepLinkAction? = nil
    @Published public var passwordPromptConnection: SavedConnectionItem? = nil
    @Published public var pendingRawSQL: String = ""
    @Published public var pendingRawSafeMode: CoreSafeModeAssessment? = nil
    @Published public var previewPlan: CoreCommitPlan? = nil

    private struct CachedTableViewport {
        let schema: String
        let table: String
        let columns: [CoreColumnMeta]
        let rows: [[CoreViewportCell]]
        let resultHandle: UInt64
        let executionMs: UInt64
        let sortColumn: String?
        let sortDescending: Bool
        let pageOffset: Int
        let hiddenColumns: Set<String>
        let showFilterBar: Bool
        let filterColumn: String
        let filterOp: FilterOperatorChoice
        let filterValue: String
        let hasAppliedFilter: Bool
        let selectedRowIndex: Int?
    }

    // Ephemeral in-memory password for active PostgreSQL/Redis session (never written to disk)
    private var activeSessionPassword: String = ""
    private let persistenceEnabled: Bool
    private var isLoadingAiConfig: Bool = false
    private var ephemeralAiSecrets: [String: String] = [:]
    private var activeOps: [(id: UUID, label: String)] = []
    private var cachedTableTabs: [String: CachedTableViewport] = [:]
    private var sessionGeneration: UInt64 = 0
    private var connectAttemptGeneration: UInt64 = 0
    private var tableLoadGeneration: UInt64 = 0
    private var sqlRunGeneration: UInt64 = 0
    private var dbListGeneration: UInt64 = 0
    private var schemaRefreshGeneration: UInt64 = 0
    private var aiRequestGeneration: UInt64 = 0
    nonisolated(unsafe) private var rawSessionHandle: UInt64 = 0
    nonisolated(unsafe) private var rawResultHandle: UInt64 = 0
    nonisolated(unsafe) private var rawSqlResultHandle: UInt64 = 0
    nonisolated(unsafe) private var rawCachedResultHandles: [UInt64] = []
    private var activePostDisconnectHook: PostDisconnectHookHandle? = nil {
        didSet { rawPostDisconnectHookDir = activePostDisconnectHook?.hookDir }
    }
    nonisolated(unsafe) private var rawPostDisconnectHookDir: URL? = nil

    deinit {
        for handle in rawCachedResultHandles where handle != 0 {
            QryBaseCore.freeCursor(handle)
        }
        if rawSqlResultHandle != 0 {
            QryBaseCore.freeCursor(rawSqlResultHandle)
        }
        if rawResultHandle != 0 {
            QryBaseCore.freeCursor(rawResultHandle)
        }
        if rawSessionHandle != 0 {
            QryBaseCore.closeSession(rawSessionHandle)
        }
        ConnectionScriptRunner.triggerPostDisconnect(
            hookDir: rawPostDisconnectHookDir,
            phase: "post_disconnect",
            waitTimeoutSeconds: 0
        )
    }

    public init(persistToDisk: Bool = true) {
        self.persistenceEnabled = persistToDisk
        if persistToDisk, let loaded = Self.loadSavedConnections(), !loaded.isEmpty {
            self.connections = loaded
        } else {
            self.connections = Self.defaultDemoConnections()
        }
        var defaults: [String: AiProviderSettings] = [:]
        for p in AiProviderChoice.allCases {
            defaults[p.storageKey] = AiProviderSettings.defaults(for: p)
        }
        self.aiSettingsByProvider = defaults
        if persistToDisk {
            // Eagerly migrate any legacy Apple Keychain (`dev.qrybase.*`) entries into QryBase's
            // self-contained AES-256-GCM `secrets.qbvault` and purge Apple Keychain copies once verified.
            _ = QryBaseSecretVault.migrateAllLegacyAppleKeychainItems()
            var groups = UserDefaults.standard.stringArray(forKey: "qrybase.connectionGroups") ?? []
            for c in self.connections where !c.groupName.isEmpty && !groups.contains(c.groupName) {
                groups.append(c.groupName)
            }
            self.connectionGroups = groups
            if UserDefaults.standard.object(forKey: "qrybase.isDarkMode") != nil {
                self.isDarkMode = UserDefaults.standard.bool(forKey: "qrybase.isDarkMode")
            }
            if let savedOrigin = UserDefaults.standard.string(forKey: "qrybase.cloudOrigin"),
               let validated = Self.validateServerOrigin(savedOrigin) {
                self.cloudOrigin = validated
                self.isSelfHosted = (validated != "https://api.qrybase.dev")
            }
            if UserDefaults.standard.object(forKey: "qrybase.autoCheckUpdates") != nil {
                self.autoCheckUpdates = UserDefaults.standard.bool(forKey: "qrybase.autoCheckUpdates")
            }
            // Synchronously restore non-secret cached cloud session before frame 0 (zero flash of signed-out UI,
            // and zero Keychain prompt for users who haven't signed in).
            self.restoreCachedCloudSessionMetadata()
        }
        if persistToDisk, let cfg = Self.loadSavedAiConfig() {
            self.isLoadingAiConfig = true
            for (k, v) in cfg.providers {
                var sanitized = v
                if k == AiProviderChoice.anthropic.storageKey {
                    sanitized.authMode = .apiKey
                }
                self.aiSettingsByProvider[k] = sanitized
            }
            if let p = AiProviderChoice.fromStorageKey(cfg.activeProvider) {
                self.aiProvider = p
            }
            self.aiPrivacy = AiPrivacyChoice.fromStorageKey(cfg.privacy)
            self.isLoadingAiConfig = false
        }
    }

    public static func defaultDemoConnections() -> [SavedConnectionItem] {
        [
            SavedConnectionItem(
                name: "PixelHaven Prod (Demo)",
                engine: .sqlite,
                engineBadge: "Pg",
                engineColorHex: 0x3B82F6,
                dialect: "sqlite",
                environment: .production,
                subtitle: "10.0.4.12 : billing (built-in sandbox)",
                database: "billing",
                sqlitePath: ":memory:",
                safeMode: "guarded"
            ),
            SavedConnectionItem(
                name: "Billing Core (Demo)",
                engine: .sqlite,
                engineBadge: "My",
                engineColorHex: 0xEA580C,
                dialect: "sqlite",
                environment: .staging,
                subtitle: "db-mysql-stg.internal : billing (sandbox)",
                database: "billing",
                sqlitePath: ":memory:",
                safeMode: "alert"
            ),
            SavedConnectionItem(
                name: "QryBase Local",
                engine: .sqlite,
                engineBadge: "Sq",
                engineColorHex: 0x22C55E,
                dialect: "sqlite",
                environment: .local,
                subtitle: ":memory: (in-memory SQLite)",
                database: "main",
                sqlitePath: ":memory:",
                safeMode: "off"
            ),
        ]
    }

    // MARK: - Persistence (non-secret metadata only)
    private static var connectionsFileURL: URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?
            .appendingPathComponent("QryBase", isDirectory: true)
            .appendingPathComponent("connections.json")
    }

    private static var aiSettingsFileURL: URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?
            .appendingPathComponent("QryBase", isDirectory: true)
            .appendingPathComponent("ai_settings.json")
    }

    private static func loadSavedAiConfig() -> PersistedAiConfig? {
        guard let url = aiSettingsFileURL,
              let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(PersistedAiConfig.self, from: data)
    }

    public func persistAiSettings() {
        guard persistenceEnabled, let url = Self.aiSettingsFileURL else { return }
        let payload = PersistedAiConfig(
            activeProvider: aiProvider.storageKey,
            privacy: aiPrivacy.storageKey,
            providers: aiSettingsByProvider
        )
        do {
            let dir = url.deletingLastPathComponent()
            try FileManager.default.createDirectory(
                at: dir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            let data = try JSONEncoder().encode(payload)
            let tmpURL = dir.appendingPathComponent(".ai_settings.\(UUID().uuidString).tmp")
            let fd = Darwin.open(tmpURL.path, O_CREAT | O_EXCL | O_WRONLY, mode_t(0o600))
            guard fd >= 0 else { return }
            defer { _ = Darwin.close(fd) }
            try data.withUnsafeBytes { rawBuf in
                guard let base = rawBuf.baseAddress else { return }
                var written = 0
                while written < rawBuf.count {
                    let n = Darwin.write(fd, base.advanced(by: written), rawBuf.count - written)
                    if n <= 0 {
                        _ = Darwin.unlink(tmpURL.path)
                        throw CoreError(message: "Failed writing AI settings file")
                    }
                    written += n
                }
            }
            _ = Darwin.fsync(fd)
            if Darwin.rename(tmpURL.path, url.path) != 0 {
                _ = Darwin.unlink(tmpURL.path)
            }
        } catch {
            setError("Failed to save AI settings: \(error.localizedDescription)")
        }
    }

    private static func loadSavedConnections() -> [SavedConnectionItem]? {
        guard let url = connectionsFileURL,
              let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode([SavedConnectionItem].self, from: data)
    }

    public func persistConnections() {
        guard persistenceEnabled, let url = Self.connectionsFileURL else { return }
        do {
            let dir = url.deletingLastPathComponent()
            try FileManager.default.createDirectory(
                at: dir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path)

            let data = try JSONEncoder().encode(connections)
            let tmpURL = dir.appendingPathComponent(".connections.\(UUID().uuidString).tmp")
            let fd = Darwin.open(tmpURL.path, O_CREAT | O_EXCL | O_WRONLY, mode_t(0o600))
            guard fd >= 0 else {
                throw CoreError(message: "Failed to create private connections temp file (errno \(errno))")
            }
            defer { _ = Darwin.close(fd) }
            try data.withUnsafeBytes { rawBuf in
                guard let base = rawBuf.baseAddress else { return }
                var written = 0
                while written < rawBuf.count {
                    let n = Darwin.write(fd, base.advanced(by: written), rawBuf.count - written)
                    if n <= 0 {
                        _ = Darwin.unlink(tmpURL.path)
                        throw CoreError(message: "Failed writing connections file (errno \(errno))")
                    }
                    written += n
                }
            }
            _ = Darwin.fsync(fd)
            if Darwin.rename(tmpURL.path, url.path) != 0 {
                _ = Darwin.unlink(tmpURL.path)
                throw CoreError(message: "Failed atomic rename of connections file (errno \(errno))")
            }
        } catch {
            setError("Failed to save connections: \(error.localizedDescription)")
        }
    }

    public func addConnectionGroup(_ name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        if !connectionGroups.contains(where: { $0.caseInsensitiveCompare(trimmed) == .orderedSame }) {
            connectionGroups.append(trimmed)
        }
        if persistenceEnabled {
            UserDefaults.standard.set(connectionGroups, forKey: "qrybase.connectionGroups")
        }
        setStatus("Created group \"\(trimmed)\"")
    }

    public func removeConnectionGroup(_ name: String) {
        connectionGroups.removeAll { $0 == name }
        for idx in connections.indices where connections[idx].groupName == name {
            connections[idx].groupName = ""
        }
        if persistenceEnabled {
            UserDefaults.standard.set(connectionGroups, forKey: "qrybase.connectionGroups")
        }
        persistConnections()
        setStatus("Removed group \"\(name)\"")
    }

    public func moveOrDuplicateConnection(id: String, toGroup groupName: String, duplicate: Bool) {
        guard let idx = connections.firstIndex(where: { $0.id == id }) else { return }
        let trimmedGroup = groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedGroup.isEmpty && !connectionGroups.contains(trimmedGroup) {
            connectionGroups.append(trimmedGroup)
            if persistenceEnabled {
                UserDefaults.standard.set(connectionGroups, forKey: "qrybase.connectionGroups")
            }
        }
        if duplicate {
            var copy = duplicateConnection(connections[idx])
            if let copyIdx = connections.firstIndex(where: { $0.id == copy.id }) {
                copy.groupName = trimmedGroup
                connections[copyIdx] = copy
                persistConnections()
            }
            setStatus(trimmedGroup.isEmpty
                ? "Duplicated \(connections[idx].name)"
                : "Duplicated \(connections[idx].name) into \"\(trimmedGroup)\"")
        } else {
            connections[idx].groupName = trimmedGroup
            if activeConnection?.id == id {
                activeConnection = connections[idx]
            }
            persistConnections()
            setStatus(trimmedGroup.isEmpty
                ? "Moved \(connections[idx].name) out of group"
                : "Moved \(connections[idx].name) into \"\(trimmedGroup)\"")
        }
    }

    public func addConnection(_ conn: SavedConnectionItem, password: String? = nil) {
        if let idx = connections.firstIndex(where: { $0.id == conn.id }) {
            connections[idx] = conn
        } else {
            connections.insert(conn, at: 0)
        }
        if !conn.groupName.isEmpty && !connectionGroups.contains(conn.groupName) {
            connectionGroups.append(conn.groupName)
        }
        if activeConnection?.id == conn.id {
            activeConnection = conn
        }
        if persistenceEnabled {
            if conn.savePasswordInKeychain && !conn.promptPasswordOnConnect,
               let pw = password, !pw.isEmpty {
                ConnectionKeychain.save(password: pw, connectionID: conn.id)
            } else if !conn.savePasswordInKeychain || conn.promptPasswordOnConnect || (password != nil && password!.isEmpty) {
                ConnectionKeychain.delete(connectionID: conn.id)
            }
        }
        persistConnections()
    }

    public func loadKeychainPassword(for connectionID: String) -> String {
        guard persistenceEnabled else { return "" }
        return ConnectionKeychain.load(connectionID: connectionID) ?? ""
    }

    public func deleteConnection(id: String) {
        connections.removeAll { $0.id == id }
        if persistenceEnabled {
            ConnectionKeychain.delete(connectionID: id)
        }
        persistConnections()
    }

    @discardableResult
    public func duplicateConnection(_ source: SavedConnectionItem) -> SavedConnectionItem {
        let baseName = source.name.hasSuffix(" (Copy)") ? source.name : "\(source.name) (Copy)"
        let copy = SavedConnectionItem(
            id: UUID().uuidString,
            name: baseName,
            engine: source.engine,
            engineBadge: source.engineBadge,
            engineColorHex: source.engineColorHex,
            dialect: source.dialect,
            environment: source.environment,
            subtitle: source.subtitle,
            host: source.host,
            port: source.port,
            username: source.username,
            database: source.database,
            sqlitePath: source.sqlitePath,
            safeMode: source.safeMode,
            tlsMode: source.tlsMode,
            tlsCaPath: source.tlsCaPath,
            saslMechanism: source.saslMechanism,
            savePasswordInKeychain: source.savePasswordInKeychain,
            promptPasswordOnConnect: source.promptPasswordOnConnect,
            readOnly: source.readOnly,
            startupSql: source.startupSql,
            preConnectScript: source.preConnectScript,
            postDisconnectScript: source.postDisconnectScript,
            preConnectTimeoutSeconds: source.preConnectTimeoutSeconds,
            allowAiSchema: source.allowAiSchema,
            allowMcpReadOnly: source.allowMcpReadOnly,
            connectTimeoutSeconds: source.connectTimeoutSeconds,
            sshEnabled: source.sshEnabled,
            sshHost: source.sshHost,
            sshPort: source.sshPort,
            sshUser: source.sshUser,
            sshKeyPath: source.sshKeyPath,
            groupName: source.groupName,
            syncScope: source.syncScope,
            syncScopeLabel: source.syncScopeLabel,
            syncVersion: 0,
            syncSecretVersion: 0
        )
        let savedPw = persistenceEnabled && source.savePasswordInKeychain && !source.promptPasswordOnConnect
            ? loadKeychainPassword(for: source.id)
            : ""
        addConnection(copy, password: savedPw.isEmpty ? nil : savedPw)
        setStatus("Duplicated \(source.name) → \(copy.name)")
        return copy
    }

    public func setStatus(_ msg: String) {
        statusMessage = msg
        isErrorStatus = false
    }

    public func setError(_ msg: String) {
        statusMessage = msg
        isErrorStatus = true
    }

    // MARK: - Background Activity Tracking & Per-Tab Viewport Cache
    private func beginBackgroundOp(_ label: String) -> UUID {
        let id = UUID()
        activeOps.append((id: id, label: label))
        activeBackgroundOps = activeOps.count
        backgroundActivityLabel = label
        return id
    }

    private func endBackgroundOp(_ id: UUID) {
        activeOps.removeAll { $0.id == id }
        activeBackgroundOps = activeOps.count
        backgroundActivityLabel = activeOps.last?.label ?? ""
    }

    private func tabCacheKey(schema: String, table: String) -> String {
        "\(schema)\u{0}\(table)"
    }

    private func syncRawCachedResultHandles() {
        rawCachedResultHandles = cachedTableTabs.values.map(\.resultHandle).filter { $0 != 0 }
    }

    private func stashActiveTableToCache() {
        guard let tbl = activeTable, lastResultHandle != 0 else { return }
        let key = tabCacheKey(schema: activeTableSchema, table: tbl)
        if let existing = cachedTableTabs.removeValue(forKey: key),
           existing.resultHandle != 0 && existing.resultHandle != lastResultHandle {
            QryBaseCore.freeCursor(existing.resultHandle)
        }
        cachedTableTabs[key] = CachedTableViewport(
            schema: activeTableSchema,
            table: tbl,
            columns: currentColumns,
            rows: currentRows,
            resultHandle: lastResultHandle,
            executionMs: lastExecutionMs,
            sortColumn: sortColumn,
            sortDescending: sortDescending,
            pageOffset: pageOffset,
            hiddenColumns: hiddenColumns,
            showFilterBar: showFilterBar,
            filterColumn: filterColumn,
            filterOp: filterOp,
            filterValue: filterValue,
            hasAppliedFilter: hasAppliedFilter,
            selectedRowIndex: selectedRowIndex
        )
        // Transfer cursor ownership exclusively to cachedTableTabs (prevents double-free)
        lastResultHandle = 0
        syncRawCachedResultHandles()
    }

    @discardableResult
    private func restoreTableFromCache(schema: String, table: String) -> Bool {
        let key = tabCacheKey(schema: schema, table: table)
        guard let cached = cachedTableTabs.removeValue(forKey: key) else { return false }
        syncRawCachedResultHandles()
        if lastResultHandle != 0 && lastResultHandle != cached.resultHandle {
            QryBaseCore.freeCursor(lastResultHandle)
        }
        activeTable = cached.table
        activeTableSchema = cached.schema
        currentColumns = cached.columns
        currentRows = cached.rows
        lastResultHandle = cached.resultHandle
        lastExecutionMs = cached.executionMs
        sortColumn = cached.sortColumn
        sortDescending = cached.sortDescending
        pageOffset = cached.pageOffset
        hiddenColumns = cached.hiddenColumns
        showFilterBar = cached.showFilterBar
        filterColumn = cached.filterColumn
        filterOp = cached.filterOp
        filterValue = cached.filterValue
        hasAppliedFilter = cached.hasAppliedFilter
        selectedRowIndex = cached.selectedRowIndex
        bottomMode = .data
        isErrorStatus = false
        if sessionHandle != 0,
           let snap = try? QryBaseCore.stagedSnapshotTable(handle: sessionHandle, schema: cached.schema, table: cached.table) {
            applyStagedSnapshot(snap)
        } else {
            clearStagedUIState()
        }
        return true
    }

    private func evictCachedTable(schema: String, table: String) {
        let key = tabCacheKey(schema: schema, table: table)
        if let removed = cachedTableTabs.removeValue(forKey: key), removed.resultHandle != 0 {
            QryBaseCore.freeCursor(removed.resultHandle)
        }
        syncRawCachedResultHandles()
    }

    private func clearAllCachedTables() {
        for entry in cachedTableTabs.values where entry.resultHandle != 0 {
            QryBaseCore.freeCursor(entry.resultHandle)
        }
        cachedTableTabs.removeAll()
        rawCachedResultHandles = []
    }

    private nonisolated static let ddlKeywords: Set<String> = [
        "CREATE", "ALTER", "DROP", "RENAME", "TRUNCATE", "ATTACH", "DETACH",
    ]

    /// Uses the Rust SQL lexer in-memory (microseconds, ignores comments & string literals)
    /// to determine whether a SQL script performs schema DDL requiring catalog refresh.
    private nonisolated static func isLikelyDDL(_ sql: String, dialect: String) -> Bool {
        guard let tokens = try? QryBaseCore.highlightTokens(sql, dialect: dialect) else {
            return false
        }
        let utf8 = sql.utf8
        for tok in tokens where tok.kind == "keyword" {
            guard tok.byte_start >= 0,
                  tok.byte_end <= utf8.count,
                  tok.byte_start < tok.byte_end else { continue }
            let startIdx = utf8.index(utf8.startIndex, offsetBy: tok.byte_start)
            let endIdx = utf8.index(utf8.startIndex, offsetBy: tok.byte_end)
            if ddlKeywords.contains(String(sql[startIdx..<endIdx]).uppercased()) {
                return true
            }
        }
        return false
    }

    nonisolated private static func parseRedisDBIndex(_ raw: String) -> Int? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if trimmed.hasPrefix("db"), let idx = Int(trimmed.dropFirst(2)), idx >= 0 {
            return idx
        }
        if let idx = Int(trimmed), idx >= 0 {
            return idx
        }
        return nil
    }

    nonisolated private static func probeRedisPing(handle: UInt64) throws {
        let pingRes = try QryBaseCore.executeQuery(handle: handle, sql: "PING", maxRows: 1)
        defer { QryBaseCore.freeCursor(pingRes.result_handle) }
        if let page = try? QryBaseCore.fetchViewport(resultHandle: pingRes.result_handle, rowStart: 0, rowCount: 1),
           let firstText = page.rows.first?.first?.text,
           firstText.hasPrefix("ERR:") {
            throw CoreError(message: firstText)
        }
    }

    // MARK: - Connection Lifecycle
    public nonisolated static func performConnectionTest(_ item: SavedConnectionItem, password: String = "") -> Result<String, Error> {
        let scriptCtx = ConnectionScriptContext(from: item)
        var armedHook: PostDisconnectHookHandle? = nil
        defer {
            ConnectionScriptRunner.triggerPostDisconnect(
                hookDir: armedHook?.hookDir,
                phase: "post_disconnect_test",
                waitTimeoutSeconds: 5
            )
        }
        do {
            try ConnectionScriptRunner.runPreConnectScript(
                item.preConnectScript,
                context: scriptCtx,
                timeoutSeconds: item.preConnectTimeoutSeconds
            )
            armedHook = ConnectionScriptRunner.armPostDisconnectScript(
                item.postDisconnectScript,
                context: scriptCtx
            )
            let handle: UInt64
            switch item.engine.driverFamily {
            case .sqlite:
                let path = item.sqlitePath ?? ":memory:"
                handle = try QryBaseCore.openSQLite(path: path, readOnly: item.readOnly && path != ":memory:")
            case .postgres:
                handle = try QryBaseCore.openPostgres(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: password,
                    database: item.database,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
            case .mysql:
                handle = try QryBaseCore.openMySQL(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: password,
                    database: item.database,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
            case .redis:
                handle = try QryBaseCore.openRedis(
                    host: item.host,
                    port: item.port,
                    username: item.username,
                    password: password,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
            case .kafka:
                handle = try QryBaseCore.openKafka(
                    host: item.host,
                    port: item.port,
                    username: item.username,
                    password: password,
                    saslMechanism: item.saslMechanism,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
            case .pluginPending:
                throw CoreError(
                    message: "\(item.engine.displayName) native driver module is not bundled in v\(QryBaseCore.coreVersion()) yet. You can save this connection profile now for the upcoming driver release."
                )
            }
            defer { QryBaseCore.closeSession(handle) }
            if item.engine.driverFamily == .redis {
                try Self.probeRedisPing(handle: handle)
                if let dbIdx = Self.parseRedisDBIndex(item.database), dbIdx > 0 {
                    let selRes = try QryBaseCore.executeQuery(handle: handle, sql: "SELECT \(dbIdx)", maxRows: 1)
                    defer { QryBaseCore.freeCursor(selRes.result_handle) }
                    if let page = try? QryBaseCore.fetchViewport(resultHandle: selRes.result_handle, rowStart: 0, rowCount: 1),
                       let firstText = page.rows.first?.first?.text,
                       firstText.hasPrefix("ERR:") {
                        throw CoreError(message: firstText)
                    }
                }
            }
            let info = try? QryBaseCore.serverInfo(handle: handle)
            let versionSummary = info?.server_version.split(separator: " ").first.map(String.init) ?? item.engine.displayName
            let tlsTag = (info?.tls_active == true) ? " · TLS" : ""
            return .success("Connected successfully (\(versionSummary)\(tlsTag))")
        } catch {
            return .failure(error)
        }
    }

    public func testConnection(_ item: SavedConnectionItem, password: String = "") -> Result<String, Error> {
        Self.performConnectionTest(item, password: password)
    }

    public func testConnectionAsync(_ item: SavedConnectionItem, password: String = "") async -> Result<String, Error> {
        await Task.detached(priority: .userInitiated) {
            Self.performConnectionTest(item, password: password)
        }.value
    }

    public func openConnection(
        _ item: SavedConnectionItem,
        password: String = "",
        seedDemoIfMemory: Bool = true,
        autoOpenDefaultTab: Bool = false
    ) {
        let usesNetworkAuth = item.engine.driverFamily == .postgres
            || item.engine.driverFamily == .mysql
            || item.engine.driverFamily == .redis
            || item.engine.driverFamily == .kafka
        if usesNetworkAuth,
           item.promptPasswordOnConnect,
           password.isEmpty {
            passwordPromptConnection = item
            showPasswordPromptModal = true
            return
        }
        let effectivePassword: String
        if password.isEmpty && item.savePasswordInKeychain && !item.promptPasswordOnConnect && usesNetworkAuth {
            effectivePassword = loadKeychainPassword(for: item.id)
        } else {
            effectivePassword = password
        }
        var openedHandle: UInt64 = 0
        var resolvedRedisDB: String? = nil
        var startupWarning: String? = nil
        do {
            switch item.engine.driverFamily {
            case .sqlite:
                let path = item.sqlitePath ?? ":memory:"
                openedHandle = try QryBaseCore.openSQLite(path: path, readOnly: item.readOnly && path != ":memory:")
                if seedDemoIfMemory && path == ":memory:" {
                    Self.seedSampleBillingDatabase(handle: openedHandle)
                }
            case .postgres:
                openedHandle = try QryBaseCore.openPostgres(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: effectivePassword,
                    database: item.database,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
                if item.readOnly {
                    let roRes = try QryBaseCore.executeQuery(
                        handle: openedHandle,
                        sql: "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY",
                        maxRows: 1
                    )
                    QryBaseCore.freeCursor(roRes.result_handle)
                }
            case .mysql:
                openedHandle = try QryBaseCore.openMySQL(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: effectivePassword,
                    database: item.database,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
                if item.readOnly {
                    let roRes = try QryBaseCore.executeQuery(
                        handle: openedHandle,
                        sql: "SET SESSION TRANSACTION READ ONLY",
                        maxRows: 1
                    )
                    QryBaseCore.freeCursor(roRes.result_handle)
                }
            case .redis:
                openedHandle = try QryBaseCore.openRedis(
                    host: item.host,
                    port: item.port,
                    username: item.username,
                    password: effectivePassword,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
                // Probe with PING so requirepass / ACL errors trigger password prompt immediately.
                try Self.probeRedisPing(handle: openedHandle)
                if let dbIdx = Self.parseRedisDBIndex(item.database) {
                    if dbIdx > 0 {
                        let selRes = try QryBaseCore.executeQuery(handle: openedHandle, sql: "SELECT \(dbIdx)", maxRows: 1)
                        defer { QryBaseCore.freeCursor(selRes.result_handle) }
                        if let page = try? QryBaseCore.fetchViewport(resultHandle: selRes.result_handle, rowStart: 0, rowCount: 1),
                           let firstText = page.rows.first?.first?.text,
                           firstText.hasPrefix("ERR:") {
                            throw CoreError(message: firstText)
                        }
                    }
                    resolvedRedisDB = "db\(dbIdx)"
                }
            case .kafka:
                openedHandle = try QryBaseCore.openKafka(
                    host: item.host,
                    port: item.port,
                    username: item.username,
                    password: effectivePassword,
                    saslMechanism: item.saslMechanism,
                    tlsMode: item.tlsMode,
                    caPemPath: item.tlsCaPath ?? ""
                )
            case .pluginPending:
                throw CoreError(
                    message: "\(item.engine.displayName) native driver module is not bundled in v\(QryBaseCore.coreVersion()) yet."
                )
            }

            let trimmedStartup = item.startupSql.trimmingCharacters(in: .whitespacesAndNewlines)
            if item.engine.driverFamily != .redis && item.engine.driverFamily != .kafka && !trimmedStartup.isEmpty {
                do {
                    let stRes = try QryBaseCore.executeQuery(handle: openedHandle, sql: trimmedStartup, maxRows: 10)
                    QryBaseCore.freeCursor(stRes.result_handle)
                } catch {
                    startupWarning = "Startup SQL warning: \(error.localizedDescription)"
                }
            }

            // Do NOT eagerly load all databases on connect — fetch only active DB metadata & server info.
            // Full database list is loaded lazily on demand when opening `Open database (⌘K)`.
            let sInfo = try? QryBaseCore.serverInfo(handle: openedHandle)
            let resolvedActiveDB: String = {
                if let rdb = resolvedRedisDB { return rdb }
                if let sdb = sInfo?.database, !sdb.isEmpty { return sdb }
                return item.database
            }()
            let schemaList = (try? QryBaseCore.listSchemas(handle: openedHandle)) ?? []
            let resolvedSchema: String = {
                if item.engine.driverFamily == .mysql {
                    return resolvedActiveDB
                }
                if item.engine.driverFamily == .sqlite {
                    return "main"
                }
                if item.engine.driverFamily == .redis {
                    return resolvedActiveDB
                }
                if item.engine.driverFamily == .kafka {
                    return "kafka"
                }
                return schemaList.first(where: { $0 == "public" }) ?? schemaList.first ?? "public"
            }()
            let introspected = try QryBaseCore.introspectSchema(handle: openedHandle, schema: resolvedSchema)

            // Only tear down the previous session AFTER the new connection & introspection succeeded,
            // so a failed switchDatabase() never destroys active tabs or uncommitted edits.
            closeActiveSession()

            self.sessionHandle = openedHandle
            openedHandle = 0
            self.activeConnection = item
            self.activeSessionPassword = effectivePassword
            self.serverVersion = sInfo?.server_version ?? ""
            self.sessionTlsActive = sInfo?.tls_active ?? false
            self.databases = resolvedActiveDB.isEmpty ? [] : [resolvedActiveDB]
            self.databasesLoaded = false
            self.activeDatabase = resolvedActiveDB
            self.schemas = schemaList
            self.activeSchema = resolvedSchema
            self.schema = introspected
            self.hiddenColumns = []
            self.sortColumn = nil
            self.sortDescending = false
            self.pageOffset = 0
            self.tabs = []
            self.activeTabID = nil
            self.isErrorStatus = false

            // Start clean on empty workspace canvas (TablePlus parity) unless autoOpenDefaultTab is explicitly requested.
            if autoOpenDefaultTab {
                let defaultTable = self.schema?.tables.first(where: { $0.name == "users" })?.name
                    ?? self.schema?.tables.first?.name
                if let tbl = defaultTable {
                    openTableTab(tbl, schema: resolvedSchema)
                }
            }
            if let warning = startupWarning {
                setError(warning)
            } else if !self.isErrorStatus {
                let roSuffix = item.readOnly ? " · Read-Only" : ""
                setStatus("Connected via qrybase-core \(QryBaseCore.coreVersion())\(roSuffix)")
            }
        } catch {
            if openedHandle != 0 {
                QryBaseCore.closeSession(openedHandle)
            }
            let msg = error.localizedDescription
            let lower = msg.lowercased()
            if usesNetworkAuth,
               password.isEmpty,
               (lower.contains("password") || lower.contains("auth") || lower.contains("noauth") || lower.contains("scram") || lower.contains("access denied")) {
                passwordPromptConnection = item
                showPasswordPromptModal = true
            }
            setError("Connection failed: \(msg)")
        }
    }

    public func loadDatabasesIfNeeded(force: Bool = false) {
        guard sessionHandle != 0 else { return }
        if databasesLoaded && !force { return }
        isLoadingDatabases = true
        defer { isLoadingDatabases = false }
        if let dbList = try? QryBaseCore.listDatabases(handle: sessionHandle), !dbList.isEmpty {
            var names = dbList.map(\.name)
            if !activeDatabase.isEmpty && !names.contains(activeDatabase) {
                names.insert(activeDatabase, at: 0)
            }
            self.databases = names
            self.databasesLoaded = true
        }
    }

    public func createDatabase(name: String, encoding: String = "", collation: String = "") throws {
        guard sessionHandle != 0 else {
            throw CoreError(message: "No active database session")
        }
        if activeConnection?.readOnly == true {
            throw CoreError(message: "Connection is configured as Read-Only")
        }
        try QryBaseCore.createDatabase(
            handle: sessionHandle,
            name: name,
            encoding: encoding,
            collation: collation
        )
        loadDatabasesIfNeeded(force: true)
        setStatus("Created database \"\(name.trimmingCharacters(in: .whitespacesAndNewlines))\"")
    }

    public func switchDatabase(_ dbName: String) {
        guard var conn = activeConnection, dbName != activeDatabase else { return }
        if conn.engine.driverFamily == .postgres || conn.engine.driverFamily == .mysql {
            conn.database = dbName
            let cachedDBs = self.databases
            let wasLoaded = self.databasesLoaded
            openConnection(conn, password: activeSessionPassword)
            if !self.isErrorStatus && wasLoaded {
                self.databases = cachedDBs.contains(dbName) ? cachedDBs : (cachedDBs + [dbName])
                self.databasesLoaded = true
            }
        } else if conn.engine.driverFamily == .redis {
            if let idx = Self.parseRedisDBIndex(dbName) {
                let canonicalDB = "db\(idx)"
                do {
                    let res = try QryBaseCore.executeQuery(handle: sessionHandle, sql: "SELECT \(idx)", maxRows: 1)
                    defer { QryBaseCore.freeCursor(res.result_handle) }
                    let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: 1)
                    if let first = page.rows.first?.first?.text, first.hasPrefix("ERR:") {
                        setError("Redis SELECT \(idx) failed: \(first)")
                        return
                    }
                    isErrorStatus = false
                    activeDatabase = canonicalDB
                    activeSchema = canonicalDB
                    schemas = [canonicalDB]
                    if !databases.contains(canonicalDB) {
                        databases.append(canonicalDB)
                    }
                    pageOffset = 0
                    refreshSchema()
                    if let tbl = activeTable { loadTableData(tbl) }
                    if !isErrorStatus {
                        setStatus("Switched Redis to \(canonicalDB)")
                    }
                } catch {
                    setError("Redis SELECT \(idx) failed: \(error.localizedDescription)")
                }
            }
        } else {
            activeDatabase = dbName
            refreshSchema()
        }
    }

    public func setActiveSafeMode(_ level: SafeModeChoice) {
        guard var conn = activeConnection else { return }
        conn.safeMode = level.rawValue
        activeConnection = conn
        if let idx = connections.firstIndex(where: { $0.id == conn.id }) {
            connections[idx].safeMode = level.rawValue
            persistConnections()
        }
        setStatus("Safe Mode set to \(level.label)")
    }

    public func switchSchema(_ schemaName: String) {
        guard sessionHandle != 0, schemaName != activeSchema else { return }
        do {
            let refreshed = try QryBaseCore.introspectSchema(handle: sessionHandle, schema: schemaName)
            self.activeSchema = schemaName
            self.schema = refreshed
            self.activeTable = nil
            self.activeTableSchema = schemaName
            self.isErrorStatus = false
            if let firstTbl = refreshed.tables.first?.name {
                openTableTab(firstTbl, schema: schemaName)
            } else {
                if lastResultHandle != 0 {
                    QryBaseCore.freeCursor(lastResultHandle)
                    lastResultHandle = 0
                }
                currentColumns = []
                currentRows = []
                selectedRowIndex = nil
                clearStagedUIState()
                if !activeIsSqlTab {
                    openSqlTab()
                }
            }
            if !self.isErrorStatus {
                setStatus("Switched to schema \(schemaName)")
            }
        } catch {
            setError("Schema switch failed: \(error.localizedDescription)")
        }
    }

    public func refreshSchema() {
        guard sessionHandle != 0 else { return }
        if let schemaList = try? QryBaseCore.listSchemas(handle: sessionHandle), !schemaList.isEmpty {
            self.schemas = schemaList
            if !schemaList.contains(activeSchema) {
                self.activeSchema = schemaList.first(where: { $0 == "public" }) ?? schemaList.first ?? activeSchema
            }
        }
        if databasesLoaded && activeConnection?.engine.driverFamily != .redis,
           let dbList = try? QryBaseCore.listDatabases(handle: sessionHandle), !dbList.isEmpty {
            self.databases = dbList.map(\.name)
        }
        if let refreshed = try? QryBaseCore.introspectSchema(handle: sessionHandle, schema: activeSchema) {
            self.schema = refreshed
        }
    }

    public func closeActiveSession(waitForScripts: Bool = false) {
        closeActiveSessionInternal(bumpConnectAttempt: true, waitForScripts: waitForScripts)
    }

    private func closeActiveSessionInternal(bumpConnectAttempt: Bool, waitForScripts: Bool = false) {
        sessionGeneration &+= 1
        if bumpConnectAttempt {
            connectAttemptGeneration &+= 1
        }
        tableLoadGeneration &+= 1
        sqlRunGeneration &+= 1
        dbListGeneration &+= 1
        schemaRefreshGeneration &+= 1
        inlineAiGeneration &+= 1
        inlineAiIsLoading = false
        inlineAiSelectionRange = NSRange(location: 0, length: 0)
        discardInlineAiCandidate()
        clearAllCachedTables()
        if sqlResultHandle != 0 {
            QryBaseCore.freeCursor(sqlResultHandle)
            sqlResultHandle = 0
        }
        if lastResultHandle != 0 {
            QryBaseCore.freeCursor(lastResultHandle)
            lastResultHandle = 0
        }
        if sessionHandle != 0 {
            QryBaseCore.closeSession(sessionHandle)
            sessionHandle = 0
        }
        let hookToRun = activePostDisconnectHook?.hookDir
        activePostDisconnectHook = nil
        if let hookToRun {
            if waitForScripts {
                ConnectionScriptRunner.triggerPostDisconnect(
                    hookDir: hookToRun,
                    phase: "post_disconnect",
                    waitTimeoutSeconds: 4
                )
            } else {
                Task.detached(priority: .utility) {
                    ConnectionScriptRunner.triggerPostDisconnect(
                        hookDir: hookToRun,
                        phase: "post_disconnect",
                        waitTimeoutSeconds: 0
                    )
                }
            }
        }
        activeConnection = nil
        activeSessionPassword = ""
        serverVersion = ""
        sessionTlsActive = false
        databases = []
        databasesLoaded = false
        isLoadingDatabases = false
        schemas = []
        activeDatabase = "main"
        activeSchema = "public"
        aiSessionApproved = false
        aiResponse = ""
        aiExtractedSQL = ""
        aiResponseIsSQL = false
        aiErrorMessage = ""
        aiUsageSummary = ""
        aiIsLoading = false
        aiRequestGeneration &+= 1
        activeTable = nil
        activeTableSchema = ""
        schema = nil
        bottomMode = .data
        showFilterBar = false
        filterColumn = ""
        filterOp = .contains
        filterValue = ""
        hasAppliedFilter = false
        sortColumn = nil
        sortDescending = false
        pageOffset = 0
        hiddenColumns = []
        tabs = []
        activeTabID = nil
        currentColumns = []
        currentRows = []
        selectedRowIndex = nil
        lastExecutionMs = 0
        sqlColumns = []
        sqlRows = []
        sqlSelectedRowIndex = nil
        sqlExecutionMs = 0
        statusMessage = ""
        isErrorStatus = false
        showOpenDatabaseModal = false
        showNewDatabaseModal = false
        showOpenAnythingModal = false
        showCommitPreviewModal = false
        previewPlan = nil
        showInsertRowModal = false
        showRawSQLSafeModeModal = false
        pendingRawSQL = ""
        pendingRawSafeMode = nil
        clearStagedUIState()
    }

    public func dismissAllModals() {
        showDeepLinkApprovalModal = false
        pendingDeepLink = nil
        showRawSQLSafeModeModal = false
        pendingRawSQL = ""
        pendingRawSafeMode = nil
        showCommitPreviewModal = false
        previewPlan = nil
        showPasswordPromptModal = false
        passwordPromptConnection = nil
        showInsertRowModal = false
        showOpenAnythingModal = false
        showOpenDatabaseModal = false
        showNewDatabaseModal = false
        showImportModal = false
        showEnginePickerModal = false
        showNewGroupModal = false
        showCreateConnectionModal = false
        editingConnection = nil
        showConnectionDetailsModal = false
        inspectingConnection = nil
        showSelfHostModal = false
        showAiSettingsModal = false
        showUpdateModal = false
    }

    // MARK: - Tabs, Table Browsing, Sorting, Filtering & Pagination
    @discardableResult
    public func openTableTab(_ tableName: String, schema targetSchema: String? = nil) -> Bool {
        let resolvedSchema: String = {
            if let s = targetSchema, !s.isEmpty {
                return s
            }
            if let t = self.schema?.tables.first(where: { $0.name == tableName })?.schema, !t.isEmpty {
                return t
            }
            if let v = self.schema?.views.first(where: { $0.name == tableName })?.schema, !v.isEmpty {
                return v
            }
            return activeSchema
        }()
        let isPgFamily = activeConnection?.engine.driverFamily == .postgres
        let tabSchema = isPgFamily ? resolvedSchema : ""

        // If switching back to a tab from another PostgreSQL schema, sync activeSchema & introspect it.
        if isPgFamily && !tabSchema.isEmpty && tabSchema != activeSchema {
            do {
                let refreshed = try QryBaseCore.introspectSchema(handle: sessionHandle, schema: tabSchema)
                self.activeSchema = tabSchema
                self.schema = refreshed
            } catch {
                setError("Failed to introspect schema \"\(tabSchema)\": \(error.localizedDescription)")
                return false
            }
        }

        if activeTable != tableName || activeTableSchema != tabSchema {
            sortColumn = nil
            sortDescending = false
            pageOffset = 0
            hiddenColumns = []
            filterColumn = ""
            filterOp = .contains
            filterValue = ""
            hasAppliedFilter = false
            showFilterBar = false
            currentColumns = []
            currentRows = []
            selectedRowIndex = nil
            clearStagedUIState()
        }
        activeTable = tableName
        activeTableSchema = tabSchema
        bottomMode = .data
        let tabKind = WorkspaceTabKind.tableData(schema: tabSchema, table: tableName)
        let tabTitle = (isPgFamily && !tabSchema.isEmpty && tabSchema != "public")
            ? "\(tabSchema).\(tableName)"
            : tableName
        if let existing = tabs.first(where: { $0.kind == tabKind }) {
            activeTabID = existing.id
        } else {
            let tab = WorkspaceTab(title: tabTitle, kind: tabKind)
            tabs.append(tab)
            activeTabID = tab.id
        }
        loadTableData(tableName, schema: tabSchema)
        return true
    }

    private func clearActiveTableState() {
        if lastResultHandle != 0 {
            QryBaseCore.freeCursor(lastResultHandle)
            lastResultHandle = 0
        }
        activeTable = nil
        activeTableSchema = ""
        bottomMode = .data
        showFilterBar = false
        filterColumn = ""
        filterOp = .contains
        filterValue = ""
        hasAppliedFilter = false
        sortColumn = nil
        sortDescending = false
        pageOffset = 0
        hiddenColumns = []
        currentColumns = []
        currentRows = []
        selectedRowIndex = nil
        lastExecutionMs = 0
        clearStagedUIState()
    }

    public func openSqlTab(withSQL sql: String? = nil) {
        if let sql {
            sqlText = sql
        } else if activeConnection?.sqlitePath != ":memory:" && sqlText.contains("JOIN orders o ON o.customer_id = u.id") {
            sqlText = ""
        }
        let tab = WorkspaceTab(title: "SQL Query", kind: .sqlEditor)
        tabs.append(tab)
        activeTabID = tab.id
    }

    public func closeTab(_ id: UUID) {
        guard let idx = tabs.firstIndex(where: { $0.id == id }) else { return }
        let removed = tabs.remove(at: idx)
        if activeTabID == id {
            tableLoadGeneration &+= 1
            if case .tableData(let sc, let tbl) = removed.kind {
                evictCachedTable(schema: sc, table: tbl)
                if activeTable == tbl && activeTableSchema == sc {
                    clearActiveTableState()
                }
            }
            if !tabs.isEmpty {
                let nextIdx = idx > 0 ? min(idx - 1, tabs.count - 1) : 0
                let next = tabs[nextIdx]
                switch next.kind {
                case .tableData(let sc, let tbl):
                    if activeTable == tbl && activeTableSchema == sc && lastResultHandle != 0 {
                        activeTabID = next.id
                    } else if restoreTableFromCache(schema: sc, table: tbl) {
                        activeTabID = next.id
                    } else {
                        activeTabID = next.id
                        Task { await self.openTableTabAsync(tbl, schema: sc) }
                    }
                case .sqlEditor:
                    activeTabID = next.id
                }
            } else {
                clearActiveTableState()
                activeTabID = nil
            }
        } else if case .tableData(let sc, let tbl) = removed.kind {
            evictCachedTable(schema: sc, table: tbl)
            if activeTable == tbl && activeTableSchema == sc {
                clearActiveTableState()
            }
        }
    }

    public func toggleSort(column: String) {
        if sortColumn == column {
            if sortDescending {
                sortColumn = nil
                sortDescending = false
            } else {
                sortDescending = true
            }
        } else {
            sortColumn = column
            sortDescending = false
        }
        pageOffset = 0
        if let tbl = activeTable {
            loadTableData(tbl, schema: activeTableSchema)
        }
    }

    public func nextPage() {
        guard currentRows.count >= pageSize, let tbl = activeTable else { return }
        pageOffset += pageSize
        loadTableData(tbl, schema: activeTableSchema)
    }

    public func previousPage() {
        guard pageOffset > 0, let tbl = activeTable else { return }
        pageOffset = max(0, pageOffset - pageSize)
        loadTableData(tbl, schema: activeTableSchema)
    }

    public func loadTableData(_ tableName: String, schema targetSchema: String? = nil) {
        guard sessionHandle != 0 else { return }
        let tableSchemaName = (targetSchema?.isEmpty == false ? targetSchema : nil)
            ?? (activeTable == tableName && !activeTableSchema.isEmpty ? activeTableSchema : nil)
            ?? schema?.tables.first(where: { $0.name == tableName })?.schema
            ?? schema?.views.first(where: { $0.name == tableName })?.schema
            ?? activeSchema
        let tableSchema = (activeConnection?.engine.driverFamily == .postgres) ? (tableSchemaName.isEmpty ? "public" : tableSchemaName) : ""

        var filters: [CoreFilterRule] = []
        if showFilterBar, !filterColumn.trimmingCharacters(in: .whitespaces).isEmpty {
            if !filterOp.needsValue || !filterValue.isEmpty {
                filters.append(CoreFilterRule(
                    column: filterColumn.trimmingCharacters(in: .whitespaces),
                    op: filterOp.rawValue,
                    value: filterValue
                ))
            }
        }

        do {
            let sql = try QryBaseCore.buildBrowseSQL(
                handle: sessionHandle,
                schema: tableSchema,
                table: tableName,
                filters: filters,
                orderCol: sortColumn ?? "",
                orderDesc: sortDescending,
                limit: pageSize,
                offset: pageOffset
            )
            let ok = runQueryInternal(sql, maxRows: pageSize, targetSqlBuffer: false)
            if ok {
                hasAppliedFilter = !filters.isEmpty
                if let snap = try? QryBaseCore.stagedSnapshotTable(handle: sessionHandle, schema: tableSchema, table: tableName) {
                    applyStagedSnapshot(snap)
                }
            } else {
                if !filters.isEmpty {
                    hasAppliedFilter = true
                }
                clearStagedUIState()
            }
        } catch {
            if !filters.isEmpty {
                hasAppliedFilter = true
            }
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            currentColumns = []
            currentRows = []
            selectedRowIndex = nil
            clearStagedUIState()
            setError("Browse query error: \(error.localizedDescription)")
        }
    }

    // MARK: - SQL Editor with Fail-Closed Safe Mode Gate & Auto Schema Refresh
    public func runCurrentSQL(bypassSafeMode: Bool = false) {
        runSQLText(sqlText, bypassSafeMode: bypassSafeMode)
    }

    public func runSQLText(_ rawSQL: String, bypassSafeMode: Bool = false) {
        guard sessionHandle != 0 else { return }
        let trimmed = rawSQL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        let dialect = activeConnection?.dialect ?? "postgres"
        let smLevel = activeConnection?.safeMode ?? "alert"
        let isRedis = activeConnection?.engine == .redis
        let isKafka = activeConnection?.engine == .kafka

        if activeConnection?.readOnly == true {
            do {
                let roAssess: CoreSafeModeAssessment
                if isRedis {
                    roAssess = try QryBaseCore.evaluateRedisSafeMode(command: trimmed, level: "guarded")
                } else if isKafka {
                    roAssess = try QryBaseCore.evaluateKafkaSafeMode(command: trimmed, level: "guarded")
                } else {
                    roAssess = try QryBaseCore.evaluateSafeMode(sql: trimmed, level: "guarded", dialect: dialect)
                }
                if roAssess.safety_class != "read_only" {
                    setError("Connection is configured as Read-Only; write/DDL statements are blocked.")
                    return
                }
            } catch {
                setError("Read-Only safety check failed (blocked): \(error.localizedDescription)")
                return
            }
        }

        if !bypassSafeMode {
            do {
                let assess: CoreSafeModeAssessment
                if isRedis {
                    assess = try QryBaseCore.evaluateRedisSafeMode(command: trimmed, level: smLevel)
                } else if isKafka {
                    assess = try QryBaseCore.evaluateKafkaSafeMode(command: trimmed, level: smLevel)
                } else {
                    assess = try QryBaseCore.evaluateSafeMode(sql: trimmed, level: smLevel, dialect: dialect)
                }
                if assess.action != "allow" {
                    pendingRawSQL = trimmed
                    pendingRawSafeMode = assess
                    showRawSQLSafeModeModal = true
                    return
                }
            } catch {
                // Fail closed: never execute SQL if Safe Mode evaluation fails!
                setError("Safe Mode evaluation failed (blocked for safety): \(error.localizedDescription)")
                return
            }
        }

        if queryHistory.first != trimmed {
            queryHistory.insert(trimmed, at: 0)
        }
        let maxR = sqlRowLimit == 0 ? 0 : sqlRowLimit
        let ok = runQueryInternal(trimmed, maxRows: maxR, targetSqlBuffer: true)

        if ok && isRedis,
           let currentDb = (try? QryBaseCore.listSchemas(handle: sessionHandle))?.first,
           !currentDb.isEmpty {
            let dbChanged = (currentDb != activeDatabase)
            activeDatabase = currentDb
            activeSchema = currentDb
            schemas = [currentDb]
            if !databases.contains(currentDb) {
                databases.append(currentDb)
            }
            if dbChanged {
                let prevStatus = statusMessage
                pageOffset = 0
                refreshSchema()
                if let tbl = activeTable {
                    loadTableData(tbl)
                }
                if !isErrorStatus {
                    statusMessage = prevStatus
                }
            }
        }

        // Refresh schema ONLY after DDL statements (CREATE/ALTER/DROP/RENAME/TRUNCATE),
        // never wasting remote catalog round-trips on ordinary SELECT/INSERT/UPDATE/DELETE.
        if ok && !isRedis && (Self.isLikelyDDL(trimmed, dialect: dialect) || (isKafka && trimmed.uppercased().contains("TOPIC"))) {
            refreshSchema()
        }
    }

    public func confirmPendingRawSQL(biometricVerified: Bool = false) {
        if pendingRawSafeMode?.action == "require_biometric" && !biometricVerified {
            setError("Biometric or device authentication is required by Guarded Safe Mode.")
            return
        }
        showRawSQLSafeModeModal = false
        let sql = pendingRawSQL
        pendingRawSQL = ""
        pendingRawSafeMode = nil
        guard !sql.isEmpty else { return }
        runSQLText(sql, bypassSafeMode: true)
    }

    public func beautifyCurrentSQL() {
        let dialect = activeConnection?.syntaxDialect ?? "postgres"
        if ["redis", "kafka", "mongodb", "elasticsearch", "dynamodb"].contains(dialect) {
            if dialect != "redis" && dialect != "kafka",
               let data = sqlText.data(using: .utf8),
               let obj = try? JSONSerialization.jsonObject(with: data),
               let pretty = try? JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys]),
               let prettyStr = String(data: pretty, encoding: .utf8) {
                sqlText = prettyStr
            }
            return
        }
        sqlText = QryBaseCore.beautifySQL(sqlText, dialect: dialect)
    }

    public func saveCurrentQuery(title: String) {
        let trimmedTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSQL = sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedTitle.isEmpty, !trimmedSQL.isEmpty else { return }
        savedQueries.insert(SavedQueryItem(title: trimmedTitle, sql: trimmedSQL), at: 0)
        setStatus("Saved query \"\(trimmedTitle)\"")
    }

    public func deleteSavedQuery(id: String) {
        savedQueries.removeAll { $0.id == id }
    }

    public func clearQueryHistory() {
        queryHistory.removeAll()
        setStatus("Cleared query history")
    }

    public func runFirstStatementSQL() {
        guard sessionHandle != 0 else { return }
        if activeConnection?.engine == .redis || activeConnection?.engine == .kafka {
            runCurrentSQL()
            return
        }
        let dialect = activeConnection?.dialect ?? "postgres"
        if let stmts = try? QryBaseCore.splitStatements(sqlText, dialect: dialect),
           let first = stmts.first {
            runSQLText(first.text)
            return
        }
        runCurrentSQL()
    }

    // MARK: - Staged Diffs (Composite-PK Safe Edit, Insert, Delete, Undo, Redo, Preview, Commit, Discard)
    /// Looks up table metadata matching `tableName` and, for PostgreSQL, the active/target schema.
    public func tableInfo(named tableName: String?, schema targetSchema: String? = nil) -> CoreTableInfo? {
        guard let tblName = tableName else { return nil }
        if activeConnection?.engine.driverFamily == .postgres {
            let expectedSchema = (targetSchema?.isEmpty == false ? targetSchema : nil)
                ?? (!activeTableSchema.isEmpty ? activeTableSchema : nil)
                ?? activeSchema
            if !expectedSchema.isEmpty {
                return schema?.tables.first(where: { $0.name == tblName && $0.schema == expectedSchema })
            }
        }
        return schema?.tables.first(where: { $0.name == tblName })
    }

    private static func asciiEqualsIgnoreCase(_ a: String, _ b: String) -> Bool {
        let ab = a.utf8
        let bb = b.utf8
        guard ab.count == bb.count else { return false }
        for (x, y) in zip(ab, bb) {
            let lx = (x >= 0x41 && x <= 0x5A) ? (x + 0x20) : x
            let ly = (y >= 0x41 && y <= 0x5A) ? (y + 0x20) : y
            if lx != ly { return false }
        }
        return true
    }

    /// Returns all primary key column indices in `currentColumns` for `tableName`.
    /// Returns empty array for Redis sessions or tables without a primary key (refusing unsafe PK-less row mutations).
    public func primaryKeyColumnIndices(for tableName: String?) -> [Int] {
        guard activeConnection?.engine != .redis,
              activeConnection?.engine != .kafka,
              let tableInfo = tableInfo(named: tableName) else {
            return []
        }
        let pkNames = tableInfo.columns.filter(\.is_primary_key).map(\.name)
        guard !pkNames.isEmpty else { return [] }
        let indices = pkNames.compactMap { name in
            currentColumns.firstIndex(where: { $0.name == name })
        }
        return indices.count == pkNames.count ? indices : []
    }

    public var canEditActiveTable: Bool {
        guard activeConnection?.engine != .redis,
              activeConnection?.engine != .kafka,
              activeConnection?.readOnly != true,
              let tbl = activeTable,
              tableInfo(named: tbl) != nil else {
            return false
        }
        return !primaryKeyColumnIndices(for: tbl).isEmpty
    }

    private func pkInputsForRow(_ rowIndex: Int) -> [CorePkColumnInput]? {
        let pkIndices = primaryKeyColumnIndices(for: activeTable)
        guard !pkIndices.isEmpty, currentRows.indices.contains(rowIndex) else { return nil }
        let row = currentRows[rowIndex]
        var inputs: [CorePkColumnInput] = []
        for idx in pkIndices {
            guard currentColumns.indices.contains(idx), row.indices.contains(idx) else { return nil }
            let cell = row[idx]
            inputs.append(CorePkColumnInput(
                col: currentColumns[idx].name,
                val: cell.null ? nil : cell.text,
                isNull: cell.null
            ))
        }
        return inputs
    }

    public func isGeneratedColumn(_ colName: String, table: String? = nil) -> Bool {
        guard let tableInfo = tableInfo(named: table ?? activeTable) else {
            return false
        }
        let isSqlite = activeConnection?.engine.driverFamily == .sqlite
        guard let col = tableInfo.columns.first(where: {
            isSqlite ? Self.asciiEqualsIgnoreCase($0.name, colName) : ($0.name == colName)
        }) else {
            return false
        }
        return col.extra?.uppercased().contains("GENERATED") == true
    }

    public func stageCellEdit(rowIndex: Int, colIndex: Int, newValue: String, isNull: Bool = false) {
        guard sessionHandle != 0,
              let tbl = activeTable,
              currentRows.indices.contains(rowIndex),
              currentColumns.indices.contains(colIndex),
              currentRows[rowIndex].indices.contains(colIndex) else { return }
        if activeConnection?.readOnly == true {
            setError("Connection is Read-Only; cell edits are disabled.")
            return
        }
        guard activeConnection?.engine != .redis && activeConnection?.engine != .kafka else {
            setError("Inline SQL editing is not supported on Redis/Kafka sessions.")
            return
        }
        guard let pkInputs = pkInputsForRow(rowIndex) else {
            setError("Inline editing requires a table with a primary key.")
            return
        }
        let colName = currentColumns[colIndex].name
        if isGeneratedColumn(colName, table: tbl) {
            setError("Cannot edit generated column \"\(colName)\".")
            return
        }
        let oldCell = currentRows[rowIndex][colIndex]
        let effectiveNull = isNull

        do {
            let snap = try QryBaseCore.stageEditPK(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                pkColumns: pkInputs,
                col: colName,
                oldVal: oldCell.null ? "" : oldCell.text,
                oldIsNull: oldCell.null,
                newVal: effectiveNull ? "" : newValue,
                newIsNull: effectiveNull
            )
            applyStagedSnapshot(snap)
            setStatus("\(pendingCount) pending change(s) · ⌘S to commit")
        } catch {
            setError("Stage error: \(error.localizedDescription)")
        }
    }

    public func stageNewRow(values: [String: String?]) {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        if activeConnection?.readOnly == true {
            setError("Connection is Read-Only; row insertion is disabled.")
            return
        }
        guard activeConnection?.engine != .redis && activeConnection?.engine != .kafka else {
            setError("Row insertion is not supported on Redis/Kafka sessions; use PRODUCE for Kafka.")
            return
        }
        guard tableInfo(named: tbl) != nil else {
            setError("Row insertion is only supported on tables (not views).")
            return
        }
        if let genCol = values.keys.sorted().first(where: { isGeneratedColumn($0, table: tbl) }) {
            setError("Cannot insert into generated column \"\(genCol)\".")
            return
        }
        let tempId = "new-\(UUID().uuidString.prefix(8))"
        do {
            let snap = try QryBaseCore.stageInsertTable(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                tempId: tempId,
                values: values
            )
            applyStagedSnapshot(snap)
            setStatus("Staged new row · \(pendingCount) pending change(s)")
        } catch {
            setError("Stage insert error: \(error.localizedDescription)")
        }
    }

    /// Validate and normalize a QryBase Cloud / self-hosted server origin (`https://` or loopback `http://`).
    /// Rejects look-alike hosts like `http://localhost.evil.com`, percent-encoded hosts, embedded credentials,
    /// invalid ports, paths, queries, or fragments.
    public static func validateServerOrigin(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.contains(where: { $0.isWhitespace || $0 == "\\" || $0.asciiValue.map({ $0 < 0x20 || $0 == 0x7F }) == true }),
              let comps = URLComponents(string: trimmed),
              let scheme = comps.scheme?.lowercased(),
              let rawHost = comps.host?.lowercased(),
              !rawHost.isEmpty,
              comps.user == nil,
              comps.password == nil,
              comps.query == nil,
              comps.fragment == nil,
              comps.path.isEmpty || comps.path == "/" else {
            return nil
        }
        // Foundation on macOS 14+ / iOS 18+ returns bracketed IPv6 hosts like "[::1]" from URLComponents.host.
        let host: String
        if rawHost.hasPrefix("[") || rawHost.hasSuffix("]") {
            guard rawHost.hasPrefix("["), rawHost.hasSuffix("]"), rawHost.count > 2 else {
                return nil
            }
            let inner = String(rawHost.dropFirst().dropLast())
            guard inner.contains(":"), !inner.contains("["), !inner.contains("]") else {
                return nil
            }
            host = inner
        } else {
            host = rawHost
        }
        // Reject percent-encoded host obfuscation (e.g. `https://127.0.0.%31`).
        let expectedBracketedHost = host.contains(":") ? "[\(host)]" : host
        if let pctHost = comps.percentEncodedHost?.lowercased(),
           pctHost != host && pctHost != expectedBracketedHost {
            return nil
        }
        // Restrict host characters to valid DNS labels or IPv6 hex/colons.
        let validHostChars = host.unicodeScalars.allSatisfy { sc in
            (sc.value >= 0x30 && sc.value <= 0x39)
                || (sc.value >= 0x61 && sc.value <= 0x7A)
                || sc == "." || sc == "-" || sc == ":"
        }
        guard validHostChars else { return nil }
        let isLoopback = host == "localhost" || host == "127.0.0.1" || host == "::1"
        guard scheme == "https" || (scheme == "http" && isLoopback) else {
            return nil
        }
        let hostPart = host.contains(":") ? "[\(host)]" : host
        if let port = comps.port {
            guard (1...65535).contains(port) else { return nil }
            if (scheme == "https" && port == 443) || (scheme == "http" && port == 80) {
                return "\(scheme)://\(hostPart)"
            }
            return "\(scheme)://\(hostPart):\(port)"
        }
        return "\(scheme)://\(hostPart)"
    }

    public func stageDeleteRow(rowIndex: Int) {
        guard sessionHandle != 0, let tbl = activeTable, currentRows.indices.contains(rowIndex), !currentColumns.isEmpty else { return }
        if activeConnection?.readOnly == true {
            setError("Connection is Read-Only; row deletion is disabled.")
            return
        }
        guard activeConnection?.engine != .redis && activeConnection?.engine != .kafka else {
            setError("Row deletion is not supported on Redis/Kafka sessions.")
            return
        }
        guard let pkInputs = pkInputsForRow(rowIndex) else {
            setError("Row deletion requires a table with a primary key.")
            return
        }
        var origRow: [String: String?] = [:]
        for (i, col) in currentColumns.enumerated() where i < currentRows[rowIndex].count {
            if isGeneratedColumn(col.name, table: tbl) {
                continue
            }
            let cell = currentRows[rowIndex][i]
            origRow.updateValue(cell.null ? nil : cell.text, forKey: col.name)
        }
        do {
            let snap = try QryBaseCore.stageDeletePK(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                pkColumns: pkInputs,
                originalRow: origRow
            )
            applyStagedSnapshot(snap)
            setStatus("Staged row deletion · \(pendingCount) pending change(s)")
        } catch {
            setError("Stage delete error: \(error.localizedDescription)")
        }
    }

    public func undoStagedChange() {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        do {
            let snap = try QryBaseCore.undoStagedTable(handle: sessionHandle, schema: activeTableSchemaName(), table: tbl)
            applyStagedSnapshot(snap)
            setStatus("Undid staged change (\(pendingCount) pending)")
        } catch {
            setError("Undo failed: \(error.localizedDescription)")
        }
    }

    public func redoStagedChange() {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        do {
            let snap = try QryBaseCore.redoStagedTable(handle: sessionHandle, schema: activeTableSchemaName(), table: tbl)
            applyStagedSnapshot(snap)
            setStatus("Redid staged change (\(pendingCount) pending)")
        } catch {
            setError("Redo failed: \(error.localizedDescription)")
        }
    }

    private func activeTableSchemaName() -> String {
        guard activeConnection?.engine.driverFamily == .postgres else {
            return ""
        }
        if !activeTableSchema.isEmpty {
            return activeTableSchema
        }
        if let tbl = activeTable,
           let info = schema?.tables.first(where: { $0.name == tbl }),
           !info.schema.isEmpty {
            return info.schema
        }
        return activeSchema
    }

    public func openCommitPreview() {
        guard sessionHandle != 0, let tbl = activeTable, pendingCount > 0 else { return }
        let sm = activeConnection?.safeMode ?? "alert"
        do {
            previewPlan = try QryBaseCore.previewStagedSQL(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                safeMode: sm
            )
            showCommitPreviewModal = true
        } catch {
            setError("Preview error: \(error.localizedDescription)")
        }
    }

    public func confirmCommitStaged(biometricVerified: Bool = false) {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        if activeConnection?.readOnly == true {
            setError("Connection is Read-Only; committing staged writes is blocked.")
            return
        }
        let sm = activeConnection?.safeMode ?? "alert"
        do {
            let affected = try QryBaseCore.commitStagedChecked(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                safeMode: sm,
                confirmed: true,
                biometricVerified: biometricVerified
            )
            clearStagedUIState()
            showCommitPreviewModal = false
            previewPlan = nil
            refreshSchema()
            loadTableData(tbl, schema: activeTableSchema)
            if !isErrorStatus {
                setStatus("Committed cleanly (\(affected) row(s) affected)")
            }
        } catch {
            setError("Commit failed: \(error.localizedDescription)")
        }
    }

    public func discardStagedChanges() {
        guard sessionHandle != 0 else { return }
        if let tbl = activeTable {
            QryBaseCore.discardStagedTable(handle: sessionHandle, schema: activeTableSchemaName(), table: tbl)
        } else {
            QryBaseCore.discardStaged(handle: sessionHandle)
        }
        clearStagedUIState()
        setStatus("Discarded all staged changes")
    }

    private func clearStagedUIState() {
        pendingCount = 0
        canUndo = false
        canRedo = false
        stagedCells = [:]
        stagedNullCells = []
        deletedRowIndices = []
        stagedInsertedRows = []
    }

    private static func encodeUiPkComponent(_ raw: String) -> String {
        var out = ""
        out.reserveCapacity(raw.utf8.count)
        for scalar in raw.unicodeScalars {
            switch scalar {
            case "%": out.append("%25")
            case "=": out.append("%3D")
            case "&": out.append("%26")
            default: out.unicodeScalars.append(scalar)
            }
        }
        return out
    }

    private func applyStagedSnapshot(_ snap: CoreStagedSnapshot) {
        pendingCount = snap.pending_count
        canUndo = snap.can_undo
        canRedo = snap.can_redo
        stagedInsertedRows = snap.inserted_rows

        let pkIndices = primaryKeyColumnIndices(for: activeTable)
        var rowByPkKey: [[UInt8]: Int] = [:]
        if !pkIndices.isEmpty {
            for (idx, row) in currentRows.enumerated() {
                if pkIndices.allSatisfy({ $0 < row.count && $0 < currentColumns.count }) {
                    let key = pkIndices
                        .map { colIdx -> String in
                            let colName = Self.encodeUiPkComponent(currentColumns[colIdx].name)
                            let cell = row[colIdx]
                            if cell.null {
                                return "\(colName)=N:"
                            }
                            return "\(colName)=V:\(Self.encodeUiPkComponent(cell.text))"
                        }
                        .joined(separator: "&")
                    rowByPkKey[Array(key.utf8)] = idx
                }
            }
        }

        var nextCells: [StagedCellKey: String] = [:]
        var nextNulls: Set<StagedCellKey> = []
        for e in snap.edits {
            if let rIdx = rowByPkKey[Array(e.pk_key.utf8)] {
                let cellKey = StagedCellKey(rowIndex: rIdx, colName: e.column)
                nextCells[cellKey] = e.new_value
                if e.is_null == true {
                    nextNulls.insert(cellKey)
                }
            }
        }
        stagedCells = nextCells
        stagedNullCells = nextNulls

        var nextDeleted: Set<Int> = []
        for pkKey in snap.deleted_pks {
            if let rIdx = rowByPkKey[Array(pkKey.utf8)] {
                nextDeleted.insert(rIdx)
            }
        }
        deletedRowIndices = nextDeleted
    }

    // MARK: - Export, Backup, Restore & Import
    public func exportCurrentResult(format: String) -> String? {
        let handle = activeIsSqlTab ? sqlResultHandle : lastResultHandle
        guard handle != 0 else { return nil }
        let tbl: String
        if activeIsSqlTab {
            tbl = "query_result"
        } else if let tblName = activeTable {
            if activeConnection?.engine.driverFamily == .postgres,
               !activeTableSchema.isEmpty,
               activeTableSchema != "public",
               !activeTableSchema.contains("."),
               !tblName.contains(".") {
                tbl = "\(activeTableSchema).\(tblName)"
            } else {
                tbl = tblName
            }
        } else {
            tbl = "query_result"
        }
        let dialect = activeConnection?.dialect ?? "postgres"
        do {
            return try QryBaseCore.exportResult(resultHandle: handle, format: format, table: tbl, dialect: dialect)
        } catch {
            setError("Export failed: \(error.localizedDescription)")
            return nil
        }
    }

    public func generateSQLBackup(for conn: SavedConnectionItem, password: String = "") throws -> String {
        let handle: UInt64
        switch conn.engine.driverFamily {
        case .sqlite:
            let path = conn.sqlitePath ?? ":memory:"
            handle = try QryBaseCore.openSQLite(path: path, readOnly: path != ":memory:")
            if path == ":memory:" {
                Self.seedSampleBillingDatabase(handle: handle)
            }
        case .postgres:
            handle = try QryBaseCore.openPostgres(
                host: conn.host,
                port: conn.port,
                user: conn.username,
                password: password,
                database: conn.database,
                tlsMode: conn.tlsMode,
                caPemPath: conn.tlsCaPath ?? ""
            )
        case .mysql:
            handle = try QryBaseCore.openMySQL(
                host: conn.host,
                port: conn.port,
                user: conn.username,
                password: password,
                database: conn.database,
                tlsMode: conn.tlsMode,
                caPemPath: conn.tlsCaPath ?? ""
            )
        case .redis, .kafka, .pluginPending:
            throw CoreError(message: "SQL dump backup is only supported for bundled SQL engines")
        }
        defer { QryBaseCore.closeSession(handle) }

        var allTables: [CoreTableInfo] = []
        if conn.engine.driverFamily == .postgres {
            let schemaNames = try QryBaseCore.listSchemas(handle: handle)
            let targets = schemaNames.isEmpty ? ["public"] : schemaNames
            for sc in targets {
                let sch = try QryBaseCore.introspectSchema(handle: handle, schema: sc)
                allTables.append(contentsOf: sch.tables)
            }
        } else {
            let sch = try QryBaseCore.introspectSchema(handle: handle, schema: conn.database)
            allTables = sch.tables
        }
        var lines: [String] = [
            "-- QryBase SQL Backup (\(conn.name))",
            "-- Generated by qrybase-core \(QryBaseCore.coreVersion())",
            "",
        ]
        let isMysql = conn.engine.driverFamily == .mysql
        let quoteId: (String) -> String = { raw in
            if isMysql {
                return "`\(raw.replacingOccurrences(of: "`", with: "``"))`"
            }
            return "\"\(raw.replacingOccurrences(of: "\"", with: "\"\""))\""
        }
        for tbl in allTables {
            let qualified: String = {
                if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                    return "\(quoteId(tbl.schema)).\(quoteId(tbl.name))"
                }
                return quoteId(tbl.name)
            }()
            let pkCols = tbl.columns.filter(\.is_primary_key)
            let inlinePK = pkCols.count == 1
            var defs = tbl.columns.map { col -> String in
                var parts = [quoteId(col.name), col.data_type]
                if inlinePK && col.is_primary_key { parts.append("PRIMARY KEY") }
                if !col.nullable && !(inlinePK && col.is_primary_key) { parts.append("NOT NULL") }
                return parts.joined(separator: " ")
            }
            if pkCols.count > 1 {
                let pkList = pkCols.map { quoteId($0.name) }.joined(separator: ", ")
                defs.append("PRIMARY KEY (\(pkList))")
            }
            let colDefs = defs.joined(separator: ", ")
            lines.append("-- Table: \(tbl.name)")
            if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                lines.append("CREATE SCHEMA IF NOT EXISTS \(quoteId(tbl.schema));")
                lines.append("SET search_path TO \(quoteId(tbl.schema));")
            }
            if !colDefs.isEmpty {
                lines.append("CREATE TABLE IF NOT EXISTS \(qualified) (\(colDefs));")
            }
            let res = try QryBaseCore.executeQuery(handle: handle, sql: "SELECT * FROM \(qualified);", maxRows: 0)
            defer { QryBaseCore.freeCursor(res.result_handle) }
            let sqlInserts = try QryBaseCore.exportResult(
                resultHandle: res.result_handle,
                format: "sql",
                table: tbl.name,
                dialect: conn.dialect
            )
            if !sqlInserts.isEmpty {
                lines.append(sqlInserts)
            }
            if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                lines.append("RESET search_path;")
            }
        }
        return lines.joined(separator: "\n")
    }

    public func importTablePlusXML(_ xml: String) throws -> Int {
        let imported = try QryBaseCore.importTablePlusPlist(xml)
        var added = 0
        var skippedEngines: [String] = []
        for item in imported {
            do {
                addConnection(try mapImported(item))
                added += 1
            } catch {
                skippedEngines.append(item.engine)
            }
        }
        if added == 0 && !skippedEngines.isEmpty {
            throw CoreError(message: "Unsupported engine(s) in TablePlus import: \(skippedEngines.joined(separator: ", ")). Currently supported natively: PostgreSQL, SQLite, Redis.")
        }
        if !skippedEngines.isEmpty {
            setStatus("Imported \(added) connection(s) (skipped unsupported engine(s): \(skippedEngines.joined(separator: ", ")))")
        } else {
            setStatus("Imported \(added) connection(s) from TablePlus")
        }
        return added
    }

    public func importURLString(_ rawURL: String, name: String = "") throws {
        let imported = try QryBaseCore.importConnectionURL(rawURL, name: name)
        addConnection(try mapImported(imported))
        setStatus("Imported connection \"\(imported.name)\"")
    }

    @discardableResult
    public func importKafkaConfig(
        _ rawContent: String,
        format: String = "auto",
        defaultName: String = ""
    ) throws -> (count: Int, hadPassword: Bool, sourceFormat: String) {
        let imported = try QryBaseCore.importKafkaConfig(rawContent, format: format, defaultName: defaultName)
        var added = 0
        var anyPassword = false
        let detected = imported.first?.source_format ?? format
        for entry in imported {
            var mapped = try mapImported(entry.config)
            mapped.saslMechanism = entry.sasl_mechanism
            let mechTag = entry.sasl_mechanism == "none" ? "" : " · \(entry.sasl_mechanism)"
            mapped.subtitle = "\(mapped.host):\(mapped.port)\(mechTag)"
            addConnection(mapped)
            added += 1
            if entry.had_password { anyPassword = true }
        }
        let label: String
        switch detected {
        case "redpanda": label = "Redpanda"
        case "lenses": label = "Lenses.io"
        case "properties": label = "Kafka client.properties"
        default: label = "Kafka"
        }
        if anyPassword {
            setStatus("Imported \(added) \(label) connection(s) — enter SASL password on connect")
        } else {
            setStatus("Imported \(added) \(label) connection(s)")
        }
        return (added, anyPassword, detected)
    }

    private func mapImported(_ item: CoreImportedConnection) throws -> SavedConnectionItem {
        let engine: ConnectionEngine
        switch item.engine.lowercased() {
        case "postgres", "postgresql":
            engine = .postgres
        case "redshift":
            engine = .redshift
        case "cockroach", "cockroachdb":
            engine = .cockroach
        case "greenplum":
            engine = .greenplum
        case "mysql":
            engine = .mysql
        case "mariadb", "singlestore":
            engine = .mariadb
        case "redis", "valkey":
            engine = .redis
        case "kafka", "redpanda":
            engine = .kafka
        case "sqlite", "sqlite3":
            engine = .sqlite
        case "libsql":
            engine = .libsql
        default:
            throw CoreError(message: "Engine '\(item.engine)' is not yet supported for direct import in this build (supported natively: PostgreSQL, Redshift, Cockroach, Greenplum, MySQL, MariaDB, SQLite, LibSQL, Redis, Kafka).")
        }
        let env = ConnectionEnvironment(rawValue: item.environment.lowercased()) ?? .local
        let resolvedDB: String = {
            if engine.driverFamily == .redis {
                if let idx = Self.parseRedisDBIndex(item.database ?? "0") {
                    return "db\(idx)"
                }
                return "db0"
            }
            return item.database ?? engine.defaultDatabase
        }()
        let subtitle = item.file_path ?? "\(item.host):\(item.port) : \(resolvedDB)"
        let resolvedSafeMode: String = {
            if let sm = item.safe_mode?.lowercased(), ["off", "alert", "guarded"].contains(sm) {
                return sm
            }
            return env == .production ? "guarded" : (env == .staging ? "alert" : "off")
        }()
        return SavedConnectionItem(
            id: item.id,
            name: item.name,
            engine: engine,
            environment: env,
            subtitle: subtitle,
            host: item.host.isEmpty ? "127.0.0.1" : item.host,
            port: item.port == 0 ? engine.defaultPort : item.port,
            username: item.username ?? engine.defaultUsername,
            database: resolvedDB,
            sqlitePath: engine.driverFamily == .sqlite ? item.file_path : nil,
            safeMode: resolvedSafeMode,
            tlsMode: item.tls_mode ?? engine.defaultTlsMode,
            tlsCaPath: item.tls_ca_path,
            readOnly: item.read_only ?? false,
            allowAiSchema: item.ai_policy?.lowercased() != "never"
        )
    }

    // MARK: - AI Provider Settings, Keychain Secrets & Live Multi-Provider Assistant

    private func aiSecretKey(_ kind: String, provider: AiProviderChoice) -> String {
        "\(kind):\(provider.storageKey)"
    }

    private func saveAiSecret(_ value: String, kind: String, provider: AiProviderChoice) {
        let key = aiSecretKey(kind, provider: provider)
        if persistenceEnabled {
            AiKeychain.save(secret: value, account: key)
        } else if value.isEmpty {
            ephemeralAiSecrets.removeValue(forKey: key)
        } else {
            ephemeralAiSecrets[key] = value
        }
    }

    private func loadAiSecret(kind: String, provider: AiProviderChoice) -> String {
        let key = aiSecretKey(kind, provider: provider)
        if persistenceEnabled {
            return AiKeychain.load(account: key) ?? ""
        }
        return ephemeralAiSecrets[key] ?? ""
    }

    public func aiSettings(for provider: AiProviderChoice) -> AiProviderSettings {
        var settings = aiSettingsByProvider[provider.storageKey] ?? AiProviderSettings.defaults(for: provider)
        if !provider.supportsOAuth {
            settings.authMode = .apiKey
        }
        return settings
    }

    public func loadAiApiKey(for provider: AiProviderChoice) -> String {
        loadAiSecret(kind: "api_key", provider: provider)
    }

    public func loadAiOAuthAccessToken(for provider: AiProviderChoice) -> String {
        loadAiSecret(kind: "oauth_access", provider: provider)
    }

    public func loadAiOAuthRefreshToken(for provider: AiProviderChoice) -> String {
        loadAiSecret(kind: "oauth_refresh", provider: provider)
    }

    public func loadAiOAuthClientSecret(for provider: AiProviderChoice) -> String {
        loadAiSecret(kind: "oauth_client_secret", provider: provider)
    }

    public func isAiProviderConfigured(_ provider: AiProviderChoice) -> Bool {
        let settings = aiSettings(for: provider)
        switch provider {
        case .qryBaseFree:
            return !cloudOrigin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        case .localOffline:
            return true
        case .ollama, .openAICompatible:
            return !settings.baseURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        case .anthropic:
            return !loadAiApiKey(for: .anthropic).isEmpty
        case .cloudflare:
            let hasAcct = !settings.cloudflareAccountID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                || settings.baseURL.contains("/ai/v1")
                || settings.baseURL.contains("/workers-ai/v1")
            return hasAcct && !loadAiApiKey(for: .cloudflare).isEmpty
        case .openAI, .gemini:
            if settings.authMode == .oauth {
                return !loadAiOAuthAccessToken(for: provider).isEmpty
            }
            return !loadAiApiKey(for: provider).isEmpty
        }
    }

    /// True if the user has configured at least one personal BYOK/OAuth/Ollama AI provider.
    public var hasPersonalAiProviderConfigured: Bool {
        let personal: [AiProviderChoice] = [.openAI, .gemini, .anthropic, .cloudflare]
        if personal.contains(where: { isAiProviderConfigured($0) }) {
            return true
        }
        return aiProvider == .ollama || aiProvider == .openAICompatible
    }

    /// Resolves the provider used by the inline SQL AI composer:
    /// - Uses the active configured provider if set.
    /// - Falls back to `QryBase Free AI (Cloudflare)` when no personal key is configured yet.
    public var inlineAiEffectiveProvider: AiProviderChoice {
        if aiProvider == .localOffline && !hasPersonalAiProviderConfigured {
            return .qryBaseFree
        }
        return aiProvider
    }

    public func saveAiProviderConfig(
        provider: AiProviderChoice,
        settings: AiProviderSettings,
        apiKey: String? = nil,
        oauthClientSecret: String? = nil,
        activate: Bool = false
    ) {
        var clean = settings
        if !provider.supportsOAuth {
            clean.authMode = .apiKey
        }
        if clean.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            clean.model = provider.defaultModel
        }
        if clean.baseURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            clean.baseURL = provider.defaultBaseURL
        }
        aiSettingsByProvider[provider.storageKey] = clean
        if let apiKey {
            saveAiSecret(apiKey.trimmingCharacters(in: .whitespacesAndNewlines), kind: "api_key", provider: provider)
        }
        if let oauthClientSecret {
            saveAiSecret(oauthClientSecret.trimmingCharacters(in: .whitespacesAndNewlines), kind: "oauth_client_secret", provider: provider)
        }
        if activate {
            aiProvider = provider
        }
        persistAiSettings()
    }

    public func signOutAiOAuth(for provider: AiProviderChoice) {
        saveAiSecret("", kind: "oauth_access", provider: provider)
        saveAiSecret("", kind: "oauth_refresh", provider: provider)
        var settings = aiSettings(for: provider)
        settings.oauthEmail = nil
        settings.oauthExpiresAtUnix = nil
        aiSettingsByProvider[provider.storageKey] = settings
        persistAiSettings()
    }

    public func startAiOAuthFlowAsync(
        provider: AiProviderChoice,
        clientID: String,
        clientSecret: String = ""
    ) async throws -> CoreAiOAuthStartResult {
        guard provider.supportsOAuth, let rustKind = provider.rustKind else {
            throw CoreError(
                code: "permission_denied",
                message: provider == .anthropic
                    ? "Claude (Anthropic) does not allow OAuth or subscription login in third-party apps. Use an Anthropic API key instead."
                    : "Browser sign-in is only supported for OpenAI and Google Gemini."
            )
        }
        let cid = clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        let secret = clientSecret.trimmingCharacters(in: .whitespacesAndNewlines)
        return try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.aiOAuthStart(provider: rustKind, clientID: cid, clientSecret: secret)
        }.value
    }

    public func completeAiOAuthFlowAsync(
        provider: AiProviderChoice,
        flowID: UInt64,
        clientID: String,
        clientSecret: String = "",
        timeoutSecs: UInt64 = 180
    ) async throws -> CoreAiOAuthTokenResult {
        let result = try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.aiOAuthWait(flowID: flowID, timeoutSecs: timeoutSecs)
        }.value
        saveAiSecret(result.access_token, kind: "oauth_access", provider: provider)
        if let refresh = result.refresh_token, !refresh.isEmpty {
            saveAiSecret(refresh, kind: "oauth_refresh", provider: provider)
        }
        let cleanSecret = clientSecret.trimmingCharacters(in: .whitespacesAndNewlines)
        if !cleanSecret.isEmpty {
            saveAiSecret(cleanSecret, kind: "oauth_client_secret", provider: provider)
        }
        var settings = aiSettings(for: provider)
        settings.authMode = .oauth
        settings.oauthClientID = clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.oauthEmail = result.email
        settings.oauthExpiresAtUnix = result.expires_at_unix
        aiSettingsByProvider[provider.storageKey] = settings
        persistAiSettings()
        return result
    }

    public func cancelAiOAuthFlow(_ flowID: UInt64) {
        Task.detached(priority: .utility) {
            QryBaseCore.aiOAuthCancel(flowID: flowID)
        }
    }

    /// Resolve a fresh credential for the given provider, transparently refreshing expired OAuth tokens off the UI thread.
    private func resolveFreshAiCredentialAsync(
        provider: AiProviderChoice,
        settings: AiProviderSettings,
        apiKeyOverride: String? = nil
    ) async throws -> (authMode: String, credential: String) {
        switch provider {
        case .qryBaseFree:
            return ("none", "")
        case .ollama:
            return ("none", "")
        case .openAICompatible:
            let key = (apiKeyOverride ?? loadAiApiKey(for: provider)).trimmingCharacters(in: .whitespacesAndNewlines)
            return (key.isEmpty ? "none" : "api_key", key)
        case .anthropic:
            let key = (apiKeyOverride ?? loadAiApiKey(for: .anthropic)).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !key.isEmpty else {
                throw CoreError(code: "authentication_failed", message: "Add your Anthropic API key in AI Settings first.")
            }
            return ("api_key", key)
        case .cloudflare:
            let key = (apiKeyOverride ?? loadAiApiKey(for: .cloudflare)).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !key.isEmpty else {
                throw CoreError(code: "authentication_failed", message: "Add your Cloudflare Workers AI API token and Account ID in AI Settings first.")
            }
            return ("api_key", key)
        case .openAI, .gemini:
            if settings.authMode == .oauth {
                var accessToken = loadAiOAuthAccessToken(for: provider)
                let refreshToken = loadAiOAuthRefreshToken(for: provider)
                let nowUnix = UInt64(Date().timeIntervalSince1970)
                let needsRefresh = accessToken.isEmpty
                    || (settings.oauthExpiresAtUnix != nil && nowUnix + 60 >= (settings.oauthExpiresAtUnix ?? 0))
                if needsRefresh, !refreshToken.isEmpty, let rustKind = provider.rustKind, !settings.oauthClientID.isEmpty {
                    let cid = settings.oauthClientID
                    let csec = loadAiOAuthClientSecret(for: provider)
                    let refreshed = try await Task.detached(priority: .userInitiated) {
                        try QryBaseCore.aiOAuthRefresh(
                            provider: rustKind,
                            clientID: cid,
                            clientSecret: csec,
                            refreshToken: refreshToken
                        )
                    }.value
                    accessToken = refreshed.access_token
                    saveAiSecret(refreshed.access_token, kind: "oauth_access", provider: provider)
                    if let newRefresh = refreshed.refresh_token, !newRefresh.isEmpty {
                        saveAiSecret(newRefresh, kind: "oauth_refresh", provider: provider)
                    }
                    var updated = aiSettings(for: provider)
                    if let email = refreshed.email, !email.isEmpty {
                        updated.oauthEmail = email
                    }
                    updated.oauthExpiresAtUnix = refreshed.expires_at_unix
                    aiSettingsByProvider[provider.storageKey] = updated
                    persistAiSettings()
                }
                guard !accessToken.isEmpty else {
                    let loginLabel = provider == .openAI ? "Sign in with ChatGPT" : "Sign in with Google"
                    throw CoreError(
                        code: "authentication_failed",
                        message: "Not signed in to \(provider.rawValue). Open AI Settings to click \"\(loginLabel)\" or switch to an API key."
                    )
                }
                return ("oauth_bearer", accessToken)
            } else {
                let key = (apiKeyOverride ?? loadAiApiKey(for: provider)).trimmingCharacters(in: .whitespacesAndNewlines)
                guard !key.isEmpty else {
                    throw CoreError(code: "authentication_failed", message: "Add your \(provider.rawValue) API key in AI Settings first.")
                }
                return ("api_key", key)
            }
        case .localOffline:
            return ("none", "")
        }
    }

    public func testAiProviderAsync(
        provider: AiProviderChoice,
        settings: AiProviderSettings,
        apiKeyOverride: String? = nil
    ) async -> Result<String, Error> {
        guard provider != .localOffline, let rustKind = provider.rustKind else {
            return .success("Offline Local Schema Helper is always ready (zero network calls).")
        }
        let opID = beginBackgroundOp("Testing \(provider.shortName)…")
        defer { endBackgroundOp(opID) }
        do {
            let (authMode, cred) = try await resolveFreshAiCredentialAsync(
                provider: provider,
                settings: settings,
                apiKeyOverride: apiKeyOverride
            )
            let trimmedBase: String = {
                if provider == .qryBaseFree {
                    return cloudOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                }
                return settings.baseURL.trimmingCharacters(in: .whitespacesAndNewlines)
            }()
            let trimmedProj = settings.googleProjectID.trimmingCharacters(in: .whitespacesAndNewlines)
            let trimmedCfAcct = settings.cloudflareAccountID.trimmingCharacters(in: .whitespacesAndNewlines)
            let modelName = settings.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? provider.defaultModel
                : settings.model.trimmingCharacters(in: .whitespacesAndNewlines)
            let req = CoreAiCompleteRequest(
                provider: rustKind,
                authMode: authMode,
                model: modelName,
                baseURL: trimmedBase.isEmpty ? nil : trimmedBase,
                credential: cred,
                googleProjectID: trimmedProj.isEmpty ? nil : trimmedProj,
                cloudflareAccountID: trimmedCfAcct.isEmpty ? nil : trimmedCfAcct,
                privacyPolicy: "always",
                userApprovedSession: true,
                dialect: "postgres",
                engineVersion: nil,
                schema: nil,
                currentSQL: nil,
                taskMode: "generate",
                question: "Reply only with ```sql\nSELECT 1;\n```"
            )
            let resp = try await Task.detached(priority: .userInitiated) {
                try QryBaseCore.aiComplete(req)
            }.value
            if let rem = resp.daily_remaining, let lim = resp.daily_limit {
                inlineAiDailyRemaining = Int(rem)
                inlineAiDailyLimit = Int(lim)
            }
            let tokenNote: String = {
                if let rem = resp.daily_remaining, let lim = resp.daily_limit {
                    return " (\(rem)/\(lim) free calls left today)"
                }
                if let i = resp.input_tokens, let o = resp.output_tokens {
                    return " (\(i) in / \(o) out tokens)"
                }
                return ""
            }()
            return .success("Connected to \(provider.shortName) (\(resp.model))\(tokenNote).")
        } catch {
            return .failure(error)
        }
    }

    // MARK: - Assistant (Live Multi-Provider + Offline Fallback + Strict Privacy Policy)
    public func generateAssistantResponse() {
        let q = aiPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        aiErrorMessage = ""
        aiUsageSummary = ""
        if activeConnection?.allowAiSchema == false {
            aiResponse = "Blocked by Connection AI Policy (`Allow Schema Metadata for AI` is disabled in Connection Settings)."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }
        if aiPrivacy == .never {
            aiResponse = "Blocked by AI Privacy Policy (`Never`). Switch policy to `Schema Only` to generate schema-aware SQL."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }
        if aiPrivacy == .ask && !aiSessionApproved {
            aiResponse = "Confirmation required (`Ask` policy): approve schema metadata sharing for this session before generating SQL."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }
        let tables = schema?.tables ?? []
        let lower = q.lowercased()
        let matchedTable = tables.first(where: { lower.contains($0.name.lowercased()) })
            ?? tables.first(where: { $0.name == activeTable })
            ?? tables.first

        guard let tbl = matchedTable else {
            aiResponse = "SELECT 1;"
            aiExtractedSQL = "SELECT 1;"
            aiResponseIsSQL = true
            return
        }

        let quoteIdent: (String) -> String = { raw in
            "\"\(raw.replacingOccurrences(of: "\"", with: "\"\""))\""
        }
        let cols = tbl.columns.map(\.name)
        let colList = cols.isEmpty ? "*" : cols.prefix(6).map(quoteIdent).joined(separator: ", ")
        let qTable = (activeConnection?.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public")
            ? "\(quoteIdent(tbl.schema)).\(quoteIdent(tbl.name))"
            : quoteIdent(tbl.name)
        let generated: String
        if lower.contains("count") || lower.contains("group") {
            let groupCol = quoteIdent(tbl.columns.first(where: { !$0.is_primary_key })?.name ?? cols.first ?? "id")
            generated = "SELECT \(groupCol), COUNT(*) AS total\nFROM \(qTable)\nGROUP BY \(groupCol)\nORDER BY total DESC\nLIMIT 50;"
        } else if lower.contains("null") || lower.contains("missing") {
            let nullableCol = quoteIdent(tbl.columns.first(where: \.nullable)?.name ?? cols.last ?? "id")
            generated = "SELECT \(colList)\nFROM \(qTable)\nWHERE \(nullableCol) IS NULL\nLIMIT 100;"
        } else {
            let orderCol = quoteIdent(tbl.columns.first(where: \.is_primary_key)?.name ?? cols.first ?? "id")
            generated = "SELECT \(colList)\nFROM \(qTable)\nORDER BY \(orderCol) DESC\nLIMIT 100;"
        }
        let formatted = QryBaseCore.beautifySQL(generated, dialect: activeConnection?.dialect ?? "postgres")
        aiResponse = formatted
        aiExtractedSQL = formatted
        aiResponseIsSQL = true
    }

    public func generateAssistantResponseAsync(includeCurrentSQL: Bool = false) async {
        let q = aiPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }

        if aiProvider == .localOffline {
            generateAssistantResponse()
            return
        }

        aiErrorMessage = ""
        aiUsageSummary = ""

        if activeConnection?.allowAiSchema == false {
            aiResponse = "Blocked by Connection AI Policy (`Allow Schema Metadata for AI` is disabled in Connection Settings)."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }
        if aiPrivacy == .never {
            aiResponse = "Blocked by AI Privacy Policy (`Never`). Switch policy to `Schema Only` to generate schema-aware SQL."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }
        if aiPrivacy == .ask && !aiSessionApproved {
            aiResponse = "Confirmation required (`Ask` policy): approve schema metadata sharing for this session before calling \(aiProvider.shortName)."
            aiExtractedSQL = ""
            aiResponseIsSQL = false
            return
        }

        guard let rustKind = aiProvider.rustKind else {
            generateAssistantResponse()
            return
        }

        aiRequestGeneration &+= 1
        let gen = aiRequestGeneration
        let provider = aiProvider
        let settings = aiSettings(for: provider)
        let dialect = activeConnection?.syntaxDialect ?? "postgres"
        let currentSchema = schema
        let currentSQL = includeCurrentSQL ? sqlText : nil
        let privacyPolicy = aiPrivacy.rustPolicy
        let approved = aiSessionApproved

        aiIsLoading = true
        let opID = beginBackgroundOp("Asking \(provider.shortName)…")
        defer {
            endBackgroundOp(opID)
            if aiRequestGeneration == gen {
                aiIsLoading = false
            }
        }

        do {
            let (authMode, cred) = try await resolveFreshAiCredentialAsync(provider: provider, settings: settings)
            let trimmedBase: String = {
                if provider == .qryBaseFree {
                    return cloudOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                }
                return settings.baseURL.trimmingCharacters(in: .whitespacesAndNewlines)
            }()
            let trimmedProj = settings.googleProjectID.trimmingCharacters(in: .whitespacesAndNewlines)
            let trimmedCfAcct = settings.cloudflareAccountID.trimmingCharacters(in: .whitespacesAndNewlines)
            let modelName = settings.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? provider.defaultModel
                : settings.model.trimmingCharacters(in: .whitespacesAndNewlines)
            let engineVer = Self.resolvedEngineVersionLabel(connection: activeConnection, serverVersion: serverVersion)
            let selectedSnippet: String? = (includeCurrentSQL && inlineAiSelectionRange.length > 0)
                ? Self.selectedSQLSnippet(in: sqlText, range: inlineAiSelectionRange)
                : nil
            let selLines = (includeCurrentSQL && inlineAiSelectionRange.length > 0)
                ? Self.lineBounds(in: sqlText, for: inlineAiSelectionRange)
                : nil
            let taskMode: String = {
                if selectedSnippet != nil { return "edit_selection" }
                let low = q.lowercased()
                if low.contains("fix") { return "fix" }
                if low.contains("explain") { return "explain" }
                if low.contains("optim") { return "optimize" }
                return "chat"
            }()

            let req = CoreAiCompleteRequest(
                provider: rustKind,
                authMode: authMode,
                model: modelName,
                baseURL: trimmedBase.isEmpty ? nil : trimmedBase,
                credential: cred,
                googleProjectID: trimmedProj.isEmpty ? nil : trimmedProj,
                cloudflareAccountID: trimmedCfAcct.isEmpty ? nil : trimmedCfAcct,
                privacyPolicy: privacyPolicy,
                userApprovedSession: approved,
                dialect: dialect,
                engineVersion: engineVer,
                schema: currentSchema,
                currentSQL: currentSQL,
                selectedSQL: selectedSnippet,
                selectionStartLine: selLines.map { UInt32($0.start) },
                selectionEndLine: selLines.map { UInt32($0.end) },
                taskMode: taskMode,
                question: q
            )

            let resp = try await Task.detached(priority: .userInitiated) {
                try QryBaseCore.aiComplete(req)
            }.value

            guard aiRequestGeneration == gen else { return }
            if let rem = resp.daily_remaining, let lim = resp.daily_limit {
                inlineAiDailyRemaining = Int(rem)
                inlineAiDailyLimit = Int(lim)
            }
            aiResponse = resp.text
            if let sql = resp.extracted_sql, !sql.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                aiExtractedSQL = sql
                aiResponseIsSQL = true
            } else {
                aiExtractedSQL = ""
                aiResponseIsSQL = false
            }
            if let rem = resp.daily_remaining, let lim = resp.daily_limit {
                aiUsageSummary = "\(provider.shortName) · \(resp.model) · \(rem)/\(lim) free left today"
            } else if let inp = resp.input_tokens, let out = resp.output_tokens {
                aiUsageSummary = "\(provider.shortName) · \(resp.model) · \(inp) in / \(out) out"
            } else {
                aiUsageSummary = "\(provider.shortName) · \(resp.model)"
            }
        } catch {
            guard aiRequestGeneration == gen else { return }
            aiErrorMessage = error.localizedDescription
            aiResponse = ""
            aiExtractedSQL = ""
            aiResponseIsSQL = false
        }
    }

    // MARK: - Inline SQL Query AI Composer (Selection Context + Engine Verification + Auto-Repair)

    public static func resolvedEngineVersionLabel(connection: SavedConnectionItem?, serverVersion: String) -> String {
        let trimmedVer = serverVersion.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedVer.isEmpty {
            return trimmedVer
        }
        return connection?.engine.displayName ?? "PostgreSQL"
    }

    public static func selectedSQLSnippet(in text: String, range: NSRange) -> String? {
        guard range.location != NSNotFound, range.length > 0 else { return nil }
        let ns = text as NSString
        guard range.location >= 0, range.location + range.length <= ns.length else { return nil }
        let raw = ns.substring(with: range)
        return raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : raw
    }

    public static func lineBounds(in text: String, for range: NSRange) -> (start: Int, end: Int)? {
        guard range.location != NSNotFound else { return nil }
        let ns = text as NSString
        let clampedLoc = max(0, min(range.location, ns.length))
        let clampedEnd = max(clampedLoc, min(range.location + range.length, ns.length))
        let prefix = ns.substring(to: clampedLoc)
        let selected = ns.substring(with: NSRange(location: clampedLoc, length: clampedEnd - clampedLoc))
        let startLine = prefix.reduce(into: 1) { if $1 == "\n" { $0 += 1 } }
        let extraLines = selected.reduce(into: 0) { if $1 == "\n" { $0 += 1 } }
        return (start: startLine, end: startLine + extraLines)
    }

    public static func spliceSelection(fullSQL: String, range: NSRange, replacement: String) -> String {
        let ns = fullSQL as NSString
        guard range.location != NSNotFound,
              range.location >= 0,
              range.location + range.length <= ns.length else {
            return replacement
        }
        return ns.replacingCharacters(in: range, with: replacement)
    }

    public static func extractExplanationAfterCodeBlock(from markdown: String) -> String {
        guard let firstFence = markdown.range(of: "```") else {
            return markdown.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        let afterFirst = markdown[firstFence.upperBound...]
        guard let nl = afterFirst.firstIndex(of: "\n") else { return "" }
        let body = afterFirst[markdown.index(after: nl)...]
        guard let closeFence = body.range(of: "```") else { return "" }
        let trailing = body[closeFence.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
        if !trailing.isEmpty { return trailing }
        let leading = markdown[..<firstFence.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
        return leading
    }

    /// Verifies a candidate SQL query statically and—for read-only SQL on an open session—
    /// runs a real non-executing engine `EXPLAIN` (`EXPLAIN (FORMAT TEXT)` / `EXPLAIN QUERY PLAN` / `EXPLAIN`)
    /// so every table, schema, column, alias, type, and syntax rule is verified by the live database engine.
    public nonisolated static func verifyCandidateQuery(
        fullSQL: String,
        dialect: String,
        driverFamily: EngineDriverFamily,
        sessionHandle: UInt64,
        engineLabel: String
    ) -> SqlAiVerificationStatus {
        let trimmed = fullSQL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return .failed(message: "AI did not return an executable query.")
        }

        // Stage 1: Static delimiter balance & dialect tokenization check.
        let tokens = (try? QryBaseCore.highlightTokens(trimmed, dialect: dialect)) ?? []
        var parenDepth = 0
        for tok in tokens where tok.kind == "punctuation" {
            let ns = trimmed as NSString
            if tok.utf16_start >= 0, tok.utf16_start + tok.utf16_len <= ns.length {
                let ch = ns.substring(with: NSRange(location: tok.utf16_start, length: tok.utf16_len))
                if ch == "(" { parenDepth += 1 }
                else if ch == ")" { parenDepth -= 1 }
                if parenDepth < 0 {
                    return .failed(message: "Unmatched closing parenthesis ')' in generated query.")
                }
            }
        }
        if parenDepth != 0 {
            return .failed(message: "Unbalanced parentheses (\(parenDepth) unclosed '(') in generated query.")
        }

        guard driverFamily == .postgres || driverFamily == .mysql || driverFamily == .sqlite else {
            return .syntaxChecked(detail: "Syntax checked for \(engineLabel)")
        }

        let stmts = (try? QryBaseCore.splitStatements(trimmed, dialect: dialect)) ?? []
        let nonEmptyStmts = stmts.map { $0.text.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !nonEmptyStmts.isEmpty else {
            return .failed(message: "No executable SQL statement found.")
        }

        // Stage 2: Live read-only engine verification via EXPLAIN (never executes writes/DDL!).
        guard sessionHandle != 0 else {
            return .syntaxChecked(detail: "Syntax checked (connect to verify against live schema)")
        }

        var explainedCount = 0
        var hasWriteOrDDL = false
        for stmt in nonEmptyStmts {
            let cleanStmt = stmt.hasSuffix(";") ? String(stmt.dropLast()).trimmingCharacters(in: .whitespacesAndNewlines) : stmt
            guard !cleanStmt.isEmpty else { continue }
            let decision = try? QryBaseCore.evaluateSafeMode(sql: cleanStmt, level: "guarded", dialect: dialect)
            let safetyClass = decision?.safety_class.lowercased() ?? "unknown"
            let upper = cleanStmt.uppercased()
            let canExplainReadOnly = safetyClass == "read_only" && (
                upper.hasPrefix("SELECT") || upper.hasPrefix("WITH") || upper.hasPrefix("VALUES")
            )
            if !canExplainReadOnly {
                if safetyClass != "read_only" {
                    hasWriteOrDDL = true
                }
                continue
            }

            let explainSQL: String
            switch driverFamily {
            case .postgres:
                explainSQL = "EXPLAIN (FORMAT TEXT) \(cleanStmt)"
            case .sqlite:
                explainSQL = "EXPLAIN QUERY PLAN \(cleanStmt)"
            case .mysql:
                explainSQL = "EXPLAIN \(cleanStmt)"
            case .redis, .kafka, .pluginPending:
                continue
            }

            do {
                let res = try QryBaseCore.executeQuery(handle: sessionHandle, sql: explainSQL, maxRows: 64)
                if res.result_handle != 0 {
                    QryBaseCore.freeCursor(res.result_handle)
                }
                explainedCount += 1
            } catch {
                return .failed(message: error.localizedDescription)
            }
        }

        if explainedCount > 0 && !hasWriteOrDDL {
            return .verified(
                engineLabel: engineLabel,
                detail: "Verified by \(engineLabel) planner (EXPLAIN)",
                repaired: false
            )
        }
        if hasWriteOrDDL {
            return .syntaxChecked(detail: "Syntax checked (write/DDL statement — review before executing)")
        }
        return .syntaxChecked(detail: "Syntax checked for \(engineLabel)")
    }

    public func discardInlineAiCandidate() {
        inlineAiCandidateSQL = ""
        inlineAiExplanation = ""
        inlineAiError = ""
        inlineAiUsageNote = ""
        inlineAiVerification = .none
        inlineAiTargetRange = nil
        inlineAiWasSelectionEdit = false
        inlineAiNeedsConfigPrompt = false
    }

    public func applyInlineAiCandidate() {
        let candidate = inlineAiCandidateSQL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !candidate.isEmpty else { return }
        if inlineAiWasSelectionEdit, let targetRange = inlineAiTargetRange {
            sqlText = Self.spliceSelection(fullSQL: sqlText, range: targetRange, replacement: candidate)
            let newEnd = min((sqlText as NSString).length, targetRange.location + (candidate as NSString).length)
            inlineAiSelectionRange = NSRange(location: targetRange.location, length: max(0, newEnd - targetRange.location))
            setStatus("Updated selected SQL snippet with AI")
        } else {
            sqlText = candidate
            inlineAiSelectionRange = NSRange(location: 0, length: 0)
            setStatus("Applied verified AI query to SQL editor")
        }
        discardInlineAiCandidate()
    }

    /// Generates (or updates a highlighted selection of) a verified, simplified query directly
    /// from the SQL Query Editor inline AI composer, automatically repairing engine `EXPLAIN` errors once.
    public func generateInlineSQLAsync(
        overridePrompt: String? = nil,
        taskMode: String? = nil,
        forceProvider: AiProviderChoice? = nil
    ) async {
        let promptText = (overridePrompt ?? inlineAiPrompt).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !promptText.isEmpty else { return }
        if let overridePrompt {
            inlineAiPrompt = overridePrompt
        }

        inlineAiError = ""
        inlineAiUsageNote = ""
        inlineAiNeedsConfigPrompt = false
        inlineAiCandidateSQL = ""
        inlineAiExplanation = ""
        inlineAiVerification = .none

        if activeConnection?.allowAiSchema == false {
            inlineAiError = "Blocked by Connection AI Policy (`Allow Schema Metadata for AI` is disabled in Connection Settings)."
            return
        }
        if aiPrivacy == .never {
            inlineAiError = "Blocked by AI Privacy Policy (`Never`). Switch AI Privacy to `Schema Only` or `Ask` to generate schema-aware SQL."
            return
        }
        if aiPrivacy == .ask && !aiSessionApproved {
            inlineAiError = "Approval required (`Ask` policy): enable session schema sharing before sending schema metadata to AI."
            return
        }

        let provider = forceProvider ?? inlineAiEffectiveProvider
        if provider == .localOffline {
            aiPrompt = promptText
            generateAssistantResponse()
            inlineAiCandidateSQL = aiExtractedSQL
            inlineAiExplanation = "Generated locally from active table schema (no external AI provider configured)."
            inlineAiVerification = .syntaxChecked(detail: "Offline schema template")
            inlineAiNeedsConfigPrompt = true
            return
        }

        guard let rustKind = provider.rustKind else { return }
        if !isAiProviderConfigured(provider) {
            inlineAiNeedsConfigPrompt = true
            inlineAiError = "\(provider.shortName) isn't configured yet. Add your API key/login in AI Settings or use QryBase Free Daily Cloudflare AI."
            return
        }

        inlineAiGeneration &+= 1
        let gen = inlineAiGeneration

        let capturedRange = inlineAiSelectionRange
        let selectedSnippet = inlineAiUseSelection
            ? Self.selectedSQLSnippet(in: sqlText, range: capturedRange)
            : nil
        let isSelectionEdit = selectedSnippet != nil
        let selLines = isSelectionEdit ? Self.lineBounds(in: sqlText, for: capturedRange) : nil
        let resolvedTaskMode = taskMode ?? (isSelectionEdit ? "edit_selection" : "generate")
        let fullSQLSnapshot = sqlText
        let settings = aiSettings(for: provider)
        let dialect = activeConnection?.syntaxDialect ?? "postgres"
        let driverFamily = activeConnection?.engine.driverFamily ?? .postgres
        let engineLabel = Self.resolvedEngineVersionLabel(connection: activeConnection, serverVersion: serverVersion)
        let currentSchema = schema
        let privacyPolicy = aiPrivacy.rustPolicy
        let approved = aiSessionApproved
        let activeHandle = sessionHandle
        let baseURLOverride: String? = {
            if provider == .qryBaseFree {
                let o = cloudOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                return o.isEmpty ? nil : o
            }
            let b = settings.baseURL.trimmingCharacters(in: .whitespacesAndNewlines)
            return b.isEmpty ? nil : b
        }()

        inlineAiTargetRange = isSelectionEdit ? capturedRange : nil
        inlineAiWasSelectionEdit = isSelectionEdit
        inlineAiIsLoading = true
        let opID = beginBackgroundOp(isSelectionEdit ? "Updating selection with \(provider.shortName)…" : "Generating \(engineLabel) query…")
        defer {
            endBackgroundOp(opID)
            if inlineAiGeneration == gen {
                inlineAiIsLoading = false
            }
        }

        do {
            let (authMode, cred) = try await resolveFreshAiCredentialAsync(provider: provider, settings: settings)
            let trimmedProj = settings.googleProjectID.trimmingCharacters(in: .whitespacesAndNewlines)
            let trimmedCfAcct = settings.cloudflareAccountID.trimmingCharacters(in: .whitespacesAndNewlines)
            let modelName = settings.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? provider.defaultModel
                : settings.model.trimmingCharacters(in: .whitespacesAndNewlines)

            let makeRequest: (String?, String?) -> CoreAiCompleteRequest = { prevSQL, verErr in
                CoreAiCompleteRequest(
                    provider: rustKind,
                    authMode: authMode,
                    model: modelName,
                    baseURL: baseURLOverride,
                    credential: cred,
                    googleProjectID: trimmedProj.isEmpty ? nil : trimmedProj,
                    cloudflareAccountID: trimmedCfAcct.isEmpty ? nil : trimmedCfAcct,
                    privacyPolicy: privacyPolicy,
                    userApprovedSession: approved,
                    dialect: dialect,
                    engineVersion: engineLabel,
                    schema: currentSchema,
                    currentSQL: fullSQLSnapshot.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : fullSQLSnapshot,
                    selectedSQL: selectedSnippet,
                    selectionStartLine: selLines.map { UInt32($0.start) },
                    selectionEndLine: selLines.map { UInt32($0.end) },
                    taskMode: resolvedTaskMode,
                    previousAttemptSQL: prevSQL,
                    verificationError: verErr,
                    question: promptText
                )
            }

            let firstReq = makeRequest(nil, nil)
            var resp = try await Task.detached(priority: .userInitiated) {
                try QryBaseCore.aiComplete(firstReq)
            }.value
            guard inlineAiGeneration == gen else { return }

            var candidate = (resp.extracted_sql ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if candidate.isEmpty {
                candidate = resp.text.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            // Format full-query SQL neatly while keeping selection replacements faithful to their splice boundary.
            if !isSelectionEdit && (driverFamily == .postgres || driverFamily == .mysql || driverFamily == .sqlite) {
                let pretty = QryBaseCore.beautifySQL(candidate, dialect: dialect)
                if !pretty.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    candidate = pretty
                }
            }

            inlineAiVerification = .verifying
            let fullToVerify1 = isSelectionEdit
                ? Self.spliceSelection(fullSQL: fullSQLSnapshot, range: capturedRange, replacement: candidate)
                : candidate
            var verification = await Task.detached(priority: .userInitiated) {
                Self.verifyCandidateQuery(
                    fullSQL: fullToVerify1,
                    dialect: dialect,
                    driverFamily: driverFamily,
                    sessionHandle: activeHandle,
                    engineLabel: engineLabel
                )
            }.value
            guard inlineAiGeneration == gen else { return }

            // Automatic 1-pass self-repair if live engine EXPLAIN or static syntax check failed.
            if case .failed(let verifyErr) = verification {
                let repairReq = makeRequest(fullToVerify1, verifyErr)
                let repairTask = Task.detached(priority: .userInitiated) {
                    try QryBaseCore.aiComplete(repairReq)
                }
                if let repairedResp = try? await repairTask.value {
                    guard inlineAiGeneration == gen else { return }
                    resp = repairedResp
                    var repairedCandidate = (repairedResp.extracted_sql ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                    if !repairedCandidate.isEmpty {
                        if !isSelectionEdit && (driverFamily == .postgres || driverFamily == .mysql || driverFamily == .sqlite) {
                            let pretty = QryBaseCore.beautifySQL(repairedCandidate, dialect: dialect)
                            if !pretty.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                repairedCandidate = pretty
                            }
                        }
                        candidate = repairedCandidate
                        let fullToVerify2 = isSelectionEdit
                            ? Self.spliceSelection(fullSQL: fullSQLSnapshot, range: capturedRange, replacement: candidate)
                            : candidate
                        let secondVer = await Task.detached(priority: .userInitiated) {
                            Self.verifyCandidateQuery(
                                fullSQL: fullToVerify2,
                                dialect: dialect,
                                driverFamily: driverFamily,
                                sessionHandle: activeHandle,
                                engineLabel: engineLabel
                            )
                        }.value
                        if case .verified(let eng, let detail, _) = secondVer {
                            verification = .verified(engineLabel: eng, detail: "\(detail) · auto-repaired", repaired: true)
                        } else {
                            verification = secondVer
                        }
                    }
                }
            }

            guard inlineAiGeneration == gen else { return }
            inlineAiCandidateSQL = candidate
            inlineAiExplanation = Self.extractExplanationAfterCodeBlock(from: resp.text)
            inlineAiVerification = verification
            if let rem = resp.daily_remaining, let lim = resp.daily_limit {
                inlineAiDailyRemaining = Int(rem)
                inlineAiDailyLimit = Int(lim)
                inlineAiUsageNote = "\(provider.shortName) · \(rem)/\(lim) free left today"
            } else if let inp = resp.input_tokens, let out = resp.output_tokens {
                inlineAiUsageNote = "\(provider.shortName) · \(resp.model) · \(inp) in / \(out) out"
            } else {
                inlineAiUsageNote = "\(provider.shortName) · \(resp.model)"
            }
        } catch {
            guard inlineAiGeneration == gen else { return }
            let coreErr = error as? CoreError
            if coreErr?.code == "rate_limited" || coreErr?.code == "unsupported_feature" || coreErr?.code == "authentication_failed" {
                inlineAiNeedsConfigPrompt = true
            }
            inlineAiError = error.localizedDescription
            inlineAiVerification = .none
        }
    }

    // MARK: - Signed Server-Dispatched OTA Updates
    /// Checks `<cloudOrigin>/v2/updates/latest` off `@MainActor`.
    /// Self-hosted deployments strictly query only their configured `cloudOrigin` (zero calls to `*.qrybase.dev`).
    public func checkForUpdatesAsync(silent: Bool = false) async {
        guard !isCheckingForUpdates else { return }
        let origin = cloudOrigin
        isCheckingForUpdates = true
        if !silent {
            updateStatus = .checking
        }
        let opID = beginBackgroundOp("Checking for updates…")
        defer {
            isCheckingForUpdates = false
            endBackgroundOp(opID)
        }
        do {
            let (resp, sigVerified) = try await QryBaseUpdater.checkForUpdates(serverOrigin: origin)
            if resp.updates_disabled == true {
                availableUpdate = nil
                availableUpdateSignatureVerified = false
                if !silent {
                    updateStatus = .disabled(resp.message ?? "Updates are disabled on this server.")
                }
            } else if resp.update_available, resp.artifact != nil {
                availableUpdate = resp
                availableUpdateSignatureVerified = sigVerified
                updateStatus = .available(resp, signatureVerified: sigVerified)
            } else {
                availableUpdate = nil
                availableUpdateSignatureVerified = sigVerified
                if !silent {
                    updateStatus = .upToDate(version: QryBaseUpdater.currentAppVersion, build: QryBaseUpdater.currentAppBuild)
                }
            }
        } catch {
            if !silent {
                updateStatus = .failed(error.localizedDescription)
            }
        }
    }

    /// Downloads the signed `.zip` release from the server, verifies SHA-256 + `codesign`, and prepares atomic install.
    public func downloadAndStageUpdateAsync() async {
        guard let update = availableUpdate else { return }
        let opID = beginBackgroundOp("Downloading QryBase \(update.latest_version)…")
        defer { endBackgroundOp(opID) }
        updateStatus = .downloading(progress: 0, bytesReceived: 0, totalBytes: update.artifact?.size_bytes ?? 0)
        do {
            let stagedURL = try await QryBaseUpdater.downloadAndStageUpdate(
                response: update,
                onProgress: { [weak self] frac, recv, total in
                    Task { @MainActor in
                        self?.updateStatus = .downloading(progress: frac, bytesReceived: recv, totalBytes: total)
                    }
                },
                onStage: { [weak self] stage in
                    Task { @MainActor in
                        self?.updateStatus = .verifying(stage)
                    }
                }
            )
            updateStatus = .readyToInstall(
                stagedAppURL: stagedURL,
                version: update.latest_version,
                build: update.build_number
            )
        } catch {
            updateStatus = .failed(error.localizedDescription)
        }
    }

    public func installStagedUpdateAndQuit(quitHandler: () -> Void) {
        guard case .readyToInstall(let stagedURL, _, _) = updateStatus else { return }
        do {
            try QryBaseUpdater.launchAtomicSwapAndRelaunch(stagedAppURL: stagedURL)
            quitHandler()
        } catch {
            updateStatus = .failed(error.localizedDescription)
        }
    }

    // MARK: - Deep Link Handling (`qrybase://share?token=...`, `qrybase://connect?...`, `dev.qrybase:/oauth/callback`)
    /// Stages external deep links for explicit user approval rather than silently switching cloudOrigin
    /// or persisting untrusted connections.
    public func handleDeepLink(_ url: URL) {
        let scheme = url.scheme?.lowercased() ?? ""
        guard scheme == "qrybase" || scheme == "dev.qrybase" else { return }
        guard let comps = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return }

        // Handle OAuth 2.0 PKCE callback (`dev.qrybase:/oauth/callback` or `qrybase://oauth/callback`)
        if (url.host?.lowercased() == "oauth" && url.path == "/callback") || url.path == "/oauth/callback" {
            if let errCode = comps.queryItems?.first(where: { $0.name == "error" })?.value {
                setError("Sign-in declined or failed: \(errCode)")
                return
            }
            if let code = comps.queryItems?.first(where: { $0.name == "code" })?.value, !code.isEmpty {
                let stParam = comps.queryItems?.first(where: { $0.name == "state" })?.value
                setStatus("Completing sign-in…")
                Task { [weak self] in
                    await self?.completeCloudOAuthCallbackAsync(code: code, stateParam: stParam)
                }
            }
            return
        }

        switch url.host?.lowercased() {
        case "share":
            if let token = comps.queryItems?.first(where: { $0.name == "token" })?.value,
               !token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                var requestedOrigin: String? = nil
                if let rawOrigin = comps.queryItems?.first(where: { $0.name == "origin" })?.value {
                    guard let normalized = Self.validateServerOrigin(rawOrigin) else {
                        setError("Ignored share deep link with invalid server origin.")
                        return
                    }
                    requestedOrigin = normalized
                }
                pendingDeepLink = .share(token: token, origin: requestedOrigin)
                showDeepLinkApprovalModal = true
            }
        case "connect":
            if let raw = comps.queryItems?.first(where: { $0.name == "url" })?.value {
                do {
                    let imported = try QryBaseCore.importConnectionURL(raw, name: "")
                    let preview = try mapImported(imported)
                    pendingDeepLink = .connect(url: raw, preview: preview)
                    showDeepLinkApprovalModal = true
                } catch {
                    setError("Invalid connect deep link: \(error.localizedDescription)")
                }
            }
        default:
            break
        }
    }

    public func approvePendingDeepLink() {
        guard let action = pendingDeepLink else { return }
        pendingDeepLink = nil
        showDeepLinkApprovalModal = false
        switch action {
        case .share(let token, let origin):
            if let origin {
                cloudOrigin = origin
                isSelfHosted = (origin != "https://api.qrybase.dev")
            }
            setStatus("Opened shared link token \(token.prefix(10))…")
        case .connect(_, let preview):
            addConnection(preview)
            setStatus("Added connection \"\(preview.name)\" from deep link")
        }
    }

    public func dismissPendingDeepLink() {
        pendingDeepLink = nil
        showDeepLinkApprovalModal = false
    }

    // MARK: - Internal Query Runner
    @discardableResult
    private func runQueryInternal(_ sql: String, maxRows: Int, targetSqlBuffer: Bool) -> Bool {
        do {
            if targetSqlBuffer {
                if sqlResultHandle != 0 {
                    QryBaseCore.freeCursor(sqlResultHandle)
                    sqlResultHandle = 0
                }
            } else if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            let res = try QryBaseCore.executeQuery(handle: sessionHandle, sql: sql, maxRows: maxRows)
            var newHandle = res.result_handle
            defer {
                if newHandle != 0 {
                    QryBaseCore.freeCursor(newHandle)
                }
            }
            let fetchedRows: [[CoreViewportCell]]
            if res.row_count > 0 {
                let page = try QryBaseCore.fetchViewport(resultHandle: newHandle, rowStart: 0, rowCount: res.row_count)
                fetchedRows = page.rows
            } else {
                fetchedRows = []
            }
            if targetSqlBuffer {
                sqlResultHandle = newHandle
                newHandle = 0
                sqlColumns = res.columns
                sqlRows = fetchedRows
                sqlExecutionMs = res.execution_time_ms
                sqlSelectedRowIndex = nil
            } else {
                lastResultHandle = newHandle
                newHandle = 0
                currentColumns = res.columns
                currentRows = fetchedRows
                lastExecutionMs = res.execution_time_ms
                selectedRowIndex = nil
            }
            if let affected = res.affected_rows, res.columns.isEmpty {
                setStatus("\(affected) row(s) affected in \(res.execution_time_ms) ms")
            } else {
                let trunc = res.truncated ? " (limit reached)" : ""
                setStatus("\(res.row_count) row(s)\(trunc) in \(res.execution_time_ms) ms")
            }
            return true
        } catch {
            if targetSqlBuffer {
                sqlColumns = []
                sqlRows = []
                sqlSelectedRowIndex = nil
            } else {
                currentColumns = []
                currentRows = []
                selectedRowIndex = nil
            }
            setError("SQL Error: \(error.localizedDescription)")
            return false
        }
    }

    private nonisolated static func seedSampleBillingDatabase(handle: UInt64) {
        let statements = [
            "CREATE TABLE addresses (id INTEGER PRIMARY KEY, user_id TEXT, city TEXT, country TEXT);",
            "CREATE TABLE audit_logs (id INTEGER PRIMARY KEY, actor TEXT, action TEXT, created_at TEXT);",
            "CREATE TABLE invoices (id INTEGER PRIMARY KEY, customer_id TEXT, amount_cents INTEGER, status TEXT);",
            "CREATE TABLE ledger_entries (id INTEGER PRIMARY KEY, account TEXT, delta_cents INTEGER, created_at TEXT);",
            "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER, created_at TEXT);",
            "CREATE TABLE organizations (id INTEGER PRIMARY KEY, name TEXT, plan TEXT);",
            "CREATE TABLE permissions (id INTEGER PRIMARY KEY, key TEXT, description TEXT);",
            "CREATE TABLE roles (id INTEGER PRIMARY KEY, name TEXT);",
            "CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id TEXT, ip TEXT);",
            "CREATE TABLE subscriptions (id INTEGER PRIMARY KEY, org_id TEXT, tier TEXT, seats INTEGER);",
            "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, verified_at TEXT, status TEXT NOT NULL);",
            "CREATE VIEW active_users AS SELECT id, name, role, email FROM users WHERE status = 'active';",
            "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', '2026-12-04 01:02:30', 'active');",
            "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', '2026-12-04 04:18:12', 'active');",
            "INSERT INTO users VALUES ('019ae6e3-4f90', 'Sora Takahashi', 'member', 'sora@pixelhaven.dev', '2026-12-05 09:41:05', 'active');",
            "INSERT INTO users VALUES ('019ae6e4-c217', 'Elena Rostova', 'member', 'elena@pixelhaven.dev', NULL, 'pending');",
            "INSERT INTO users VALUES ('019ae6e5-7e04', 'Marcus Cole', 'billing', 'marcus@pixelhaven.dev', '2026-12-06 14:22:48', 'active');",
            "INSERT INTO users VALUES ('019ae6e6-9a51', 'Nadia Okafor', 'viewer', 'nadia@pixelhaven.dev', NULL, 'invited');",
            "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200, '2026-12-01 09:10:00');",
            "INSERT INTO orders VALUES (2, '019ae6e2-8b3c', 'paid', 96500, '2026-12-02 11:20:00');",
            "INSERT INTO orders VALUES (3, '019ae6e3-4f90', 'paid', 54000, '2026-12-03 16:45:00');",
        ]
        for sql in statements {
            if let res = try? QryBaseCore.executeQuery(handle: handle, sql: sql, maxRows: 1) {
                QryBaseCore.freeCursor(res.result_handle)
            }
        }
    }

    // MARK: - Non-Blocking Async DB Operations (Zero UI-Thread Network I/O)

    private struct AsyncConnectionResult: Sendable {
        let handle: UInt64
        let serverVersion: String
        let tlsActive: Bool
        let activeDatabase: String
        let schemas: [String]
        let activeSchema: String
        let schema: CoreSchemaInfo
        let startupWarning: String?
        let armedPostDisconnectHook: PostDisconnectHookHandle?
    }

    private struct AsyncQueryResult: Sendable {
        let resultHandle: UInt64
        let columns: [CoreColumnMeta]
        let rows: [[CoreViewportCell]]
        let rowCount: Int
        let affectedRows: UInt64?
        let executionMs: UInt64
        let truncated: Bool
    }

    private nonisolated static func executeOffMain(
        handle: UInt64,
        sql: String,
        maxRows: Int
    ) throws -> AsyncQueryResult {
        let res = try QryBaseCore.executeQuery(handle: handle, sql: sql, maxRows: maxRows)
        var cursorHandle = res.result_handle
        defer {
            if cursorHandle != 0 {
                QryBaseCore.freeCursor(cursorHandle)
            }
        }
        let fetchedRows: [[CoreViewportCell]]
        if res.row_count > 0 {
            let page = try QryBaseCore.fetchViewport(resultHandle: cursorHandle, rowStart: 0, rowCount: res.row_count)
            fetchedRows = page.rows
        } else {
            fetchedRows = []
        }
        let owned = cursorHandle
        cursorHandle = 0
        return AsyncQueryResult(
            resultHandle: owned,
            columns: res.columns,
            rows: fetchedRows,
            rowCount: res.row_count,
            affectedRows: res.affected_rows,
            executionMs: res.execution_time_ms,
            truncated: res.truncated
        )
    }

    /// Connects to a database and loads only the active schema completely off the main UI thread.
    public func openConnectionAsync(
        _ item: SavedConnectionItem,
        password: String = "",
        seedDemoIfMemory: Bool = true,
        autoOpenDefaultTab: Bool = false
    ) async {
        let usesNetworkAuth = item.engine.driverFamily == .postgres
            || item.engine.driverFamily == .mysql
            || item.engine.driverFamily == .redis
            || item.engine.driverFamily == .kafka
        if usesNetworkAuth,
           item.promptPasswordOnConnect,
           password.isEmpty {
            passwordPromptConnection = item
            showPasswordPromptModal = true
            return
        }
        let effectivePassword: String
        if password.isEmpty && item.savePasswordInKeychain && !item.promptPasswordOnConnect && usesNetworkAuth {
            effectivePassword = loadKeychainPassword(for: item.id)
        } else {
            effectivePassword = password
        }

        connectAttemptGeneration &+= 1
        let attemptGen = connectAttemptGeneration
        let scriptCtx = ConnectionScriptContext(from: item)
        let hasBeforeScript = !item.preConnectScript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let opID = beginBackgroundOp(hasBeforeScript ? "Running pre-connect script for \(item.name)…" : "Connecting to \(item.name)…")
        defer { endBackgroundOp(opID) }

        let result: Result<AsyncConnectionResult, Error> = await Task.detached(priority: .userInitiated) {
            var openedHandle: UInt64 = 0
            var resolvedRedisDB: String? = nil
            var startupWarning: String? = nil
            var armedHook: PostDisconnectHookHandle? = nil
            do {
                try ConnectionScriptRunner.runPreConnectScript(
                    item.preConnectScript,
                    context: scriptCtx,
                    timeoutSeconds: item.preConnectTimeoutSeconds
                )
                armedHook = ConnectionScriptRunner.armPostDisconnectScript(
                    item.postDisconnectScript,
                    context: scriptCtx
                )
                switch item.engine.driverFamily {
                case .sqlite:
                    let path = item.sqlitePath ?? ":memory:"
                    openedHandle = try QryBaseCore.openSQLite(path: path, readOnly: item.readOnly && path != ":memory:")
                    if seedDemoIfMemory && path == ":memory:" {
                        Self.seedSampleBillingDatabase(handle: openedHandle)
                    }
                case .postgres:
                    openedHandle = try QryBaseCore.openPostgres(
                        host: item.host,
                        port: item.port,
                        user: item.username,
                        password: effectivePassword,
                        database: item.database,
                        tlsMode: item.tlsMode,
                        caPemPath: item.tlsCaPath ?? ""
                    )
                    if item.readOnly {
                        let roRes = try QryBaseCore.executeQuery(
                            handle: openedHandle,
                            sql: "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY",
                            maxRows: 1
                        )
                        QryBaseCore.freeCursor(roRes.result_handle)
                    }
                case .mysql:
                    openedHandle = try QryBaseCore.openMySQL(
                        host: item.host,
                        port: item.port,
                        user: item.username,
                        password: effectivePassword,
                        database: item.database,
                        tlsMode: item.tlsMode,
                        caPemPath: item.tlsCaPath ?? ""
                    )
                    if item.readOnly {
                        let roRes = try QryBaseCore.executeQuery(
                            handle: openedHandle,
                            sql: "SET SESSION TRANSACTION READ ONLY",
                            maxRows: 1
                        )
                        QryBaseCore.freeCursor(roRes.result_handle)
                    }
                case .redis:
                    openedHandle = try QryBaseCore.openRedis(
                        host: item.host,
                        port: item.port,
                        username: item.username,
                        password: effectivePassword,
                        tlsMode: item.tlsMode,
                        caPemPath: item.tlsCaPath ?? ""
                    )
                    try Self.probeRedisPing(handle: openedHandle)
                    if let dbIdx = Self.parseRedisDBIndex(item.database) {
                        if dbIdx > 0 {
                            let selRes = try QryBaseCore.executeQuery(handle: openedHandle, sql: "SELECT \(dbIdx)", maxRows: 1)
                            defer { QryBaseCore.freeCursor(selRes.result_handle) }
                            if let page = try? QryBaseCore.fetchViewport(resultHandle: selRes.result_handle, rowStart: 0, rowCount: 1),
                               let firstText = page.rows.first?.first?.text,
                               firstText.hasPrefix("ERR:") {
                                throw CoreError(message: firstText)
                            }
                        }
                        resolvedRedisDB = "db\(dbIdx)"
                    }
                case .kafka:
                    openedHandle = try QryBaseCore.openKafka(
                        host: item.host,
                        port: item.port,
                        username: item.username,
                        password: effectivePassword,
                        saslMechanism: item.saslMechanism,
                        tlsMode: item.tlsMode,
                        caPemPath: item.tlsCaPath ?? ""
                    )
                case .pluginPending:
                    throw CoreError(
                        message: "\(item.engine.displayName) native driver module is not bundled in v\(QryBaseCore.coreVersion()) yet."
                    )
                }

                let trimmedStartup = item.startupSql.trimmingCharacters(in: .whitespacesAndNewlines)
                if item.engine.driverFamily != .redis && item.engine.driverFamily != .kafka && !trimmedStartup.isEmpty {
                    do {
                        let stRes = try QryBaseCore.executeQuery(handle: openedHandle, sql: trimmedStartup, maxRows: 10)
                        QryBaseCore.freeCursor(stRes.result_handle)
                    } catch {
                        startupWarning = "Startup SQL warning: \(error.localizedDescription)"
                    }
                }

                let sInfo = try? QryBaseCore.serverInfo(handle: openedHandle)
                let resolvedActiveDB: String = {
                    if let rdb = resolvedRedisDB { return rdb }
                    if let sdb = sInfo?.database, !sdb.isEmpty { return sdb }
                    return item.database
                }()
                let schemaList = (try? QryBaseCore.listSchemas(handle: openedHandle)) ?? []
                let resolvedSchema: String = {
                    if item.engine.driverFamily == .mysql {
                        return resolvedActiveDB
                    }
                    if item.engine.driverFamily == .sqlite {
                        return "main"
                    }
                    if item.engine.driverFamily == .redis {
                        return resolvedActiveDB
                    }
                    if item.engine.driverFamily == .kafka {
                        return "kafka"
                    }
                    return schemaList.first(where: { $0 == "public" }) ?? schemaList.first ?? "public"
                }()
                let introspected = try QryBaseCore.introspectSchema(handle: openedHandle, schema: resolvedSchema)
                return .success(AsyncConnectionResult(
                    handle: openedHandle,
                    serverVersion: sInfo?.server_version ?? "",
                    tlsActive: sInfo?.tls_active ?? false,
                    activeDatabase: resolvedActiveDB,
                    schemas: schemaList,
                    activeSchema: resolvedSchema,
                    schema: introspected,
                    startupWarning: startupWarning,
                    armedPostDisconnectHook: armedHook
                ))
            } catch {
                if openedHandle != 0 {
                    QryBaseCore.closeSession(openedHandle)
                }
                ConnectionScriptRunner.triggerPostDisconnect(
                    hookDir: armedHook?.hookDir,
                    phase: "post_disconnect_connect_failed",
                    waitTimeoutSeconds: 3
                )
                return .failure(error)
            }
        }.value

        switch result {
        case .success(let payload):
            guard attemptGen == connectAttemptGeneration else {
                let staleHandle = payload.handle
                let staleHook = payload.armedPostDisconnectHook?.hookDir
                Task.detached(priority: .utility) {
                    QryBaseCore.closeSession(staleHandle)
                    ConnectionScriptRunner.triggerPostDisconnect(
                        hookDir: staleHook,
                        phase: "post_disconnect_cancelled",
                        waitTimeoutSeconds: 3
                    )
                }
                return
            }
            closeActiveSessionInternal(bumpConnectAttempt: false)
            self.activePostDisconnectHook = payload.armedPostDisconnectHook
            self.sessionHandle = payload.handle
            self.activeConnection = item
            self.activeSessionPassword = effectivePassword
            self.serverVersion = payload.serverVersion
            self.sessionTlsActive = payload.tlsActive
            self.databases = payload.activeDatabase.isEmpty ? [] : [payload.activeDatabase]
            self.databasesLoaded = false
            self.activeDatabase = payload.activeDatabase
            self.schemas = payload.schemas
            self.activeSchema = payload.activeSchema
            self.schema = payload.schema
            self.hiddenColumns = []
            self.sortColumn = nil
            self.sortDescending = false
            self.pageOffset = 0
            self.tabs = []
            self.activeTabID = nil
            self.isErrorStatus = false

            if autoOpenDefaultTab {
                let defaultTable = self.schema?.tables.first(where: { $0.name == "users" })?.name
                    ?? self.schema?.tables.first?.name
                if let tbl = defaultTable {
                    await openTableTabAsync(tbl, schema: payload.activeSchema)
                }
            }
            if let warning = payload.startupWarning {
                setError(warning)
            } else if !self.isErrorStatus {
                let roSuffix = item.readOnly ? " · Read-Only" : ""
                setStatus("Connected via qrybase-core \(QryBaseCore.coreVersion())\(roSuffix)")
            }

        case .failure(let error):
            guard attemptGen == connectAttemptGeneration else { return }
            let msg = error.localizedDescription
            let lower = msg.lowercased()
            if usesNetworkAuth,
               password.isEmpty,
               (lower.contains("password") || lower.contains("auth") || lower.contains("noauth") || lower.contains("scram") || lower.contains("access denied")) {
                passwordPromptConnection = item
                showPasswordPromptModal = true
            }
            setError("Connection failed: \(msg)")
        }
    }

    /// Lazily loads the database list off the main UI thread (no-op if already cached unless forced).
    public func loadDatabasesAsync(force: Bool = false) async {
        let handle = sessionHandle
        guard handle != 0 else { return }
        if databasesLoaded && !force { return }
        if isLoadingDatabases && !force { return }

        let sGen = sessionGeneration
        dbListGeneration &+= 1
        let myGen = dbListGeneration
        isLoadingDatabases = true
        let opID = beginBackgroundOp("Loading databases…")
        defer {
            if myGen == dbListGeneration {
                isLoadingDatabases = false
            }
            endBackgroundOp(opID)
        }

        let dbList: [CoreDatabaseInfo]? = await Task.detached(priority: .userInitiated) {
            try? QryBaseCore.listDatabases(handle: handle)
        }.value

        guard sGen == sessionGeneration, myGen == dbListGeneration else { return }
        if let dbList, !dbList.isEmpty {
            var names = dbList.map(\.name)
            if !activeDatabase.isEmpty && !names.contains(activeDatabase) {
                names.insert(activeDatabase, at: 0)
            }
            self.databases = names
            self.databasesLoaded = true
        }
    }

    /// Creates a new database on PostgreSQL/MySQL off the main UI thread and refreshes the cached DB list.
    public func createDatabaseAsync(name: String, encoding: String = "", collation: String = "") async throws {
        let handle = sessionHandle
        guard handle != 0 else {
            throw CoreError(message: "No active database session")
        }
        if activeConnection?.readOnly == true {
            throw CoreError(message: "Connection is configured as Read-Only")
        }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let opID = beginBackgroundOp("Creating \(trimmed)…")
        defer { endBackgroundOp(opID) }

        try await Task.detached(priority: .userInitiated) {
            try QryBaseCore.createDatabase(
                handle: handle,
                name: trimmed,
                encoding: encoding,
                collation: collation
            )
        }.value

        await loadDatabasesAsync(force: true)
        setStatus("Created database \"\(trimmed)\"")
    }

    /// Switches active database completely off the main UI thread while preserving the cached DB list.
    public func switchDatabaseAsync(_ dbName: String) async {
        guard var conn = activeConnection, dbName != activeDatabase else { return }
        if conn.engine.driverFamily == .postgres || conn.engine.driverFamily == .mysql {
            conn.database = dbName
            let cachedDBs = self.databases
            let wasLoaded = self.databasesLoaded
            await openConnectionAsync(conn, password: activeSessionPassword)
            if !self.isErrorStatus && wasLoaded {
                self.databases = cachedDBs.contains(dbName) ? cachedDBs : (cachedDBs + [dbName])
                self.databasesLoaded = true
            }
        } else if conn.engine.driverFamily == .redis {
            guard let idx = Self.parseRedisDBIndex(dbName) else { return }
            let handle = sessionHandle
            guard handle != 0 else { return }
            let sGen = sessionGeneration
            let canonicalDB = "db\(idx)"
            let opID = beginBackgroundOp("Switching to \(canonicalDB)…")
            defer { endBackgroundOp(opID) }

            let errMsg: String? = await Task.detached(priority: .userInitiated) {
                do {
                    let res = try QryBaseCore.executeQuery(handle: handle, sql: "SELECT \(idx)", maxRows: 1)
                    defer { QryBaseCore.freeCursor(res.result_handle) }
                    let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: 1)
                    if let first = page.rows.first?.first?.text, first.hasPrefix("ERR:") {
                        return "Redis SELECT \(idx) failed: \(first)"
                    }
                    return nil
                } catch {
                    return "Redis SELECT \(idx) failed: \(error.localizedDescription)"
                }
            }.value

            guard sGen == sessionGeneration else { return }
            if let errMsg {
                setError(errMsg)
                return
            }
            clearAllCachedTables()
            isErrorStatus = false
            activeDatabase = canonicalDB
            activeSchema = canonicalDB
            schemas = [canonicalDB]
            if !databases.contains(canonicalDB) {
                databases.append(canonicalDB)
            }
            pageOffset = 0
            await refreshSchemaAsync()
            if let tbl = activeTable {
                await loadTableDataAsync(tbl)
            }
            if !isErrorStatus {
                setStatus("Switched Redis to \(canonicalDB)")
            }
        } else {
            activeDatabase = dbName
            await refreshSchemaAsync()
        }
    }

    /// Switches active PostgreSQL schema off the main UI thread.
    public func switchSchemaAsync(_ schemaName: String) async {
        let handle = sessionHandle
        guard handle != 0, schemaName != activeSchema else { return }
        let sGen = sessionGeneration
        schemaRefreshGeneration &+= 1
        let myGen = schemaRefreshGeneration
        let opID = beginBackgroundOp("Loading schema \(schemaName)…")
        defer { endBackgroundOp(opID) }

        let result: Result<CoreSchemaInfo, Error> = await Task.detached(priority: .userInitiated) {
            do {
                return .success(try QryBaseCore.introspectSchema(handle: handle, schema: schemaName))
            } catch {
                return .failure(error)
            }
        }.value

        guard sGen == sessionGeneration, myGen == schemaRefreshGeneration else { return }
        switch result {
        case .success(let refreshed):
            self.activeSchema = schemaName
            self.schema = refreshed
            self.isErrorStatus = false
            setStatus("Switched to schema \(schemaName)")
        case .failure(let error):
            setError("Schema switch failed: \(error.localizedDescription)")
        }
    }

    /// Refreshes schemas and active schema metadata off the main UI thread without re-fetching all DBs unless requested.
    public func refreshSchemaAsync(includeDatabases: Bool = false) async {
        let handle = sessionHandle
        guard handle != 0 else { return }
        let sGen = sessionGeneration
        schemaRefreshGeneration &+= 1
        let myGen = schemaRefreshGeneration
        let currentSchema = activeSchema
        let shouldReloadDBs = includeDatabases && databasesLoaded && activeConnection?.engine.driverFamily != .redis
        let opID = beginBackgroundOp("Refreshing schema…")
        defer { endBackgroundOp(opID) }

        let payload: (schemas: [String]?, resolvedSchema: String, schema: CoreSchemaInfo?, dbs: [String]?) =
            await Task.detached(priority: .userInitiated) {
                let schemaList = try? QryBaseCore.listSchemas(handle: handle)
                var targetSchema = currentSchema
                if let list = schemaList, !list.isEmpty, !list.contains(targetSchema) {
                    targetSchema = list.first(where: { $0 == "public" }) ?? list.first ?? targetSchema
                }
                let refreshed = try? QryBaseCore.introspectSchema(handle: handle, schema: targetSchema)
                var dbNames: [String]? = nil
                if shouldReloadDBs, let list = try? QryBaseCore.listDatabases(handle: handle), !list.isEmpty {
                    dbNames = list.map(\.name)
                }
                return (schemaList, targetSchema, refreshed, dbNames)
            }.value

        guard sGen == sessionGeneration, myGen == schemaRefreshGeneration else { return }
        if let list = payload.schemas, !list.isEmpty {
            self.schemas = list
            self.activeSchema = payload.resolvedSchema
        }
        if let dbs = payload.dbs {
            self.databases = dbs
        }
        if let refreshed = payload.schema {
            self.schema = refreshed
        }
    }

    /// Opens or focuses a table tab. Restores instantly from the in-memory tab cache (0 server calls)
    /// when already open unless `forceReload` is true; otherwise loads rows off the main UI thread.
    public func openTableTabAsync(
        _ tableName: String,
        schema targetSchema: String? = nil,
        forceReload: Bool = false
    ) async {
        let handle = sessionHandle
        guard handle != 0 else { return }
        let resolvedSchema: String = {
            if let s = targetSchema, !s.isEmpty { return s }
            if let t = self.schema?.tables.first(where: { $0.name == tableName })?.schema, !t.isEmpty { return t }
            if let v = self.schema?.views.first(where: { $0.name == tableName })?.schema, !v.isEmpty { return v }
            return activeSchema
        }()
        let isPgFamily = activeConnection?.engine.driverFamily == .postgres
        let tabSchema = isPgFamily ? resolvedSchema : ""
        let tabKind = WorkspaceTabKind.tableData(schema: tabSchema, table: tableName)
        let tabTitle = (isPgFamily && !tabSchema.isEmpty && tabSchema != "public")
            ? "\(tabSchema).\(tableName)"
            : tableName

        // 1. Ensure tab exists and activate immediately for zero-latency UI response
        if let existing = tabs.first(where: { $0.kind == tabKind }) {
            activeTabID = existing.id
        } else {
            let tab = WorkspaceTab(title: tabTitle, kind: tabKind)
            tabs.append(tab)
            activeTabID = tab.id
        }

        // 2. Fast path: already active in memory and not forcing reload -> ZERO server calls!
        if !forceReload && activeTable == tableName && activeTableSchema == tabSchema && lastResultHandle != 0 {
            bottomMode = .data
            return
        }

        // 3. Stash the previously active table into tab cache before switching
        if activeTable != tableName || activeTableSchema != tabSchema {
            stashActiveTableToCache()
        }

        // 4. Fast path: restore from tab cache -> ZERO server calls!
        if !forceReload && restoreTableFromCache(schema: tabSchema, table: tableName) {
            if isPgFamily && !tabSchema.isEmpty && tabSchema != activeSchema {
                Task { await self.switchSchemaAsync(tabSchema) }
            }
            return
        }

        // 5. Cold load: reset per-table state and load off the main thread
        let sGen = sessionGeneration
        tableLoadGeneration &+= 1
        let myTableGen = tableLoadGeneration

        if activeTable != tableName || activeTableSchema != tabSchema {
            sortColumn = nil
            sortDescending = false
            pageOffset = 0
            hiddenColumns = []
            filterColumn = ""
            filterOp = .contains
            filterValue = ""
            hasAppliedFilter = false
            showFilterBar = false
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            currentColumns = []
            currentRows = []
            selectedRowIndex = nil
            clearStagedUIState()
        }
        activeTable = tableName
        activeTableSchema = tabSchema
        bottomMode = .data

        if isPgFamily && !tabSchema.isEmpty && tabSchema != activeSchema {
            let opID = beginBackgroundOp("Loading schema \(tabSchema)…")
            let schemaRes: Result<CoreSchemaInfo, Error> = await Task.detached(priority: .userInitiated) {
                do {
                    return .success(try QryBaseCore.introspectSchema(handle: handle, schema: tabSchema))
                } catch {
                    return .failure(error)
                }
            }.value
            endBackgroundOp(opID)
            guard sGen == sessionGeneration, myTableGen == tableLoadGeneration else { return }
            switch schemaRes {
            case .success(let refreshed):
                self.activeSchema = tabSchema
                self.schema = refreshed
            case .failure(let error):
                setError("Failed to introspect schema \"\(tabSchema)\": \(error.localizedDescription)")
                return
            }
        }

        await loadTableDataAsync(tableName, schema: tabSchema)
    }

    /// Executes the active table browse query off the main UI thread.
    public func loadTableDataAsync(_ tableName: String, schema targetSchema: String? = nil) async {
        let handle = sessionHandle
        guard handle != 0 else { return }
        let tableSchemaName = (targetSchema?.isEmpty == false ? targetSchema : nil)
            ?? (activeTable == tableName && !activeTableSchema.isEmpty ? activeTableSchema : nil)
            ?? schema?.tables.first(where: { $0.name == tableName })?.schema
            ?? schema?.views.first(where: { $0.name == tableName })?.schema
            ?? activeSchema
        let tableSchema = (activeConnection?.engine.driverFamily == .postgres)
            ? (tableSchemaName.isEmpty ? "public" : tableSchemaName)
            : ""

        var filters: [CoreFilterRule] = []
        if showFilterBar, !filterColumn.trimmingCharacters(in: .whitespaces).isEmpty {
            if !filterOp.needsValue || !filterValue.isEmpty {
                filters.append(CoreFilterRule(
                    column: filterColumn.trimmingCharacters(in: .whitespaces),
                    op: filterOp.rawValue,
                    value: filterValue
                ))
            }
        }
        let sortCol = sortColumn ?? ""
        let sortDesc = sortDescending
        let limit = pageSize
        let offset = pageOffset

        let sGen = sessionGeneration
        tableLoadGeneration &+= 1
        let myGen = tableLoadGeneration
        let opID = beginBackgroundOp("Loading \(tableName)…")
        defer { endBackgroundOp(opID) }

        let result: Result<(AsyncQueryResult, CoreStagedSnapshot?), Error> = await Task.detached(priority: .userInitiated) {
            do {
                let sql = try QryBaseCore.buildBrowseSQL(
                    handle: handle,
                    schema: tableSchema,
                    table: tableName,
                    filters: filters,
                    orderCol: sortCol,
                    orderDesc: sortDesc,
                    limit: limit,
                    offset: offset
                )
                let qRes = try Self.executeOffMain(handle: handle, sql: sql, maxRows: limit)
                let snap = try? QryBaseCore.stagedSnapshotTable(handle: handle, schema: tableSchema, table: tableName)
                return .success((qRes, snap))
            } catch {
                return .failure(error)
            }
        }.value

        switch result {
        case .success(let (qRes, snap)):
            guard sGen == sessionGeneration, myGen == tableLoadGeneration else {
                if qRes.resultHandle != 0 {
                    QryBaseCore.freeCursor(qRes.resultHandle)
                }
                return
            }
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
            }
            lastResultHandle = qRes.resultHandle
            currentColumns = qRes.columns
            currentRows = qRes.rows
            lastExecutionMs = qRes.executionMs
            selectedRowIndex = nil
            hasAppliedFilter = !filters.isEmpty
            if let snap {
                applyStagedSnapshot(snap)
            } else {
                clearStagedUIState()
            }
            if let affected = qRes.affectedRows, qRes.columns.isEmpty {
                setStatus("\(affected) row(s) affected in \(qRes.executionMs) ms")
            } else {
                let trunc = qRes.truncated ? " (limit reached)" : ""
                setStatus("\(qRes.rowCount) row(s)\(trunc) in \(qRes.executionMs) ms")
            }

        case .failure(let error):
            guard sGen == sessionGeneration, myGen == tableLoadGeneration else { return }
            if !filters.isEmpty {
                hasAppliedFilter = true
            }
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            currentColumns = []
            currentRows = []
            selectedRowIndex = nil
            clearStagedUIState()
            setError("Browse query error: \(error.localizedDescription)")
        }
    }

    public func toggleSortAsync(column: String) async {
        if sortColumn == column {
            if sortDescending {
                sortColumn = nil
                sortDescending = false
            } else {
                sortDescending = true
            }
        } else {
            sortColumn = column
            sortDescending = false
        }
        pageOffset = 0
        if let tbl = activeTable {
            await loadTableDataAsync(tbl, schema: activeTableSchema)
        }
    }

    public func nextPageAsync() async {
        guard currentRows.count >= pageSize, let tbl = activeTable else { return }
        pageOffset += pageSize
        await loadTableDataAsync(tbl, schema: activeTableSchema)
    }

    public func previousPageAsync() async {
        guard pageOffset > 0, let tbl = activeTable else { return }
        pageOffset = max(0, pageOffset - pageSize)
        await loadTableDataAsync(tbl, schema: activeTableSchema)
    }

    public func runCurrentSQLAsync(bypassSafeMode: Bool = false) async {
        await runSQLTextAsync(sqlText, bypassSafeMode: bypassSafeMode)
    }

    public func runFirstStatementSQLAsync() async {
        guard sessionHandle != 0 else { return }
        if activeConnection?.engine == .redis || activeConnection?.engine == .kafka {
            await runCurrentSQLAsync()
            return
        }
        let dialect = activeConnection?.dialect ?? "postgres"
        if let stmts = try? QryBaseCore.splitStatements(sqlText, dialect: dialect),
           let first = stmts.first {
            await runSQLTextAsync(first.text)
            return
        }
        await runCurrentSQLAsync()
    }

    public func runSQLTextAsync(_ rawSQL: String, bypassSafeMode: Bool = false) async {
        let handle = sessionHandle
        guard handle != 0 else { return }
        let trimmed = rawSQL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        let dialect = activeConnection?.dialect ?? "postgres"
        let smLevel = activeConnection?.safeMode ?? "alert"
        let isRedis = activeConnection?.engine == .redis
        let isKafka = activeConnection?.engine == .kafka

        if activeConnection?.readOnly == true {
            do {
                let roAssess: CoreSafeModeAssessment
                if isRedis {
                    roAssess = try QryBaseCore.evaluateRedisSafeMode(command: trimmed, level: "guarded")
                } else if isKafka {
                    roAssess = try QryBaseCore.evaluateKafkaSafeMode(command: trimmed, level: "guarded")
                } else {
                    roAssess = try QryBaseCore.evaluateSafeMode(sql: trimmed, level: "guarded", dialect: dialect)
                }
                if roAssess.safety_class != "read_only" {
                    setError("Connection is configured as Read-Only; write/DDL statements are blocked.")
                    return
                }
            } catch {
                setError("Read-Only safety check failed (blocked): \(error.localizedDescription)")
                return
            }
        }

        if !bypassSafeMode {
            do {
                let assess: CoreSafeModeAssessment
                if isRedis {
                    assess = try QryBaseCore.evaluateRedisSafeMode(command: trimmed, level: smLevel)
                } else if isKafka {
                    assess = try QryBaseCore.evaluateKafkaSafeMode(command: trimmed, level: smLevel)
                } else {
                    assess = try QryBaseCore.evaluateSafeMode(sql: trimmed, level: smLevel, dialect: dialect)
                }
                if assess.action != "allow" {
                    pendingRawSQL = trimmed
                    pendingRawSafeMode = assess
                    showRawSQLSafeModeModal = true
                    return
                }
            } catch {
                setError("Safe Mode evaluation failed (blocked for safety): \(error.localizedDescription)")
                return
            }
        }

        if queryHistory.first != trimmed {
            queryHistory.insert(trimmed, at: 0)
        }
        let maxR = sqlRowLimit == 0 ? 0 : sqlRowLimit
        let sGen = sessionGeneration
        sqlRunGeneration &+= 1
        let myRunGen = sqlRunGeneration
        let opID = beginBackgroundOp("Running query…")
        defer { endBackgroundOp(opID) }

        let result: Result<AsyncQueryResult, Error> = await Task.detached(priority: .userInitiated) {
            do {
                return .success(try Self.executeOffMain(handle: handle, sql: trimmed, maxRows: maxR))
            } catch {
                return .failure(error)
            }
        }.value

        switch result {
        case .success(let qRes):
            guard sGen == sessionGeneration, myRunGen == sqlRunGeneration else {
                if qRes.resultHandle != 0 {
                    QryBaseCore.freeCursor(qRes.resultHandle)
                }
                return
            }
            if sqlResultHandle != 0 {
                QryBaseCore.freeCursor(sqlResultHandle)
            }
            sqlResultHandle = qRes.resultHandle
            sqlColumns = qRes.columns
            sqlRows = qRes.rows
            sqlExecutionMs = qRes.executionMs
            sqlSelectedRowIndex = nil
            if let affected = qRes.affectedRows, qRes.columns.isEmpty {
                setStatus("\(affected) row(s) affected in \(qRes.executionMs) ms")
            } else {
                let trunc = qRes.truncated ? " (limit reached)" : ""
                setStatus("\(qRes.rowCount) row(s)\(trunc) in \(qRes.executionMs) ms")
            }

            if isRedis {
                let currentDb: String? = await Task.detached(priority: .userInitiated) {
                    (try? QryBaseCore.listSchemas(handle: handle))?.first
                }.value
                guard sGen == sessionGeneration else { return }
                if let currentDb, !currentDb.isEmpty {
                    let dbChanged = (currentDb != activeDatabase)
                    activeDatabase = currentDb
                    activeSchema = currentDb
                    schemas = [currentDb]
                    if !databases.contains(currentDb) {
                        databases.append(currentDb)
                    }
                    if dbChanged {
                        let prevStatus = statusMessage
                        clearAllCachedTables()
                        pageOffset = 0
                        await refreshSchemaAsync()
                        if let tbl = activeTable {
                            await loadTableDataAsync(tbl)
                        }
                        if !isErrorStatus {
                            statusMessage = prevStatus
                        }
                    }
                }
            } else if Self.isLikelyDDL(trimmed, dialect: dialect) || (isKafka && trimmed.uppercased().contains("TOPIC")) {
                // Only refresh schema catalog after actual DDL statements (CREATE/ALTER/DROP/RENAME/TRUNCATE).
                await refreshSchemaAsync()
            }

        case .failure(let error):
            guard sGen == sessionGeneration, myRunGen == sqlRunGeneration else { return }
            if sqlResultHandle != 0 {
                QryBaseCore.freeCursor(sqlResultHandle)
                sqlResultHandle = 0
            }
            sqlColumns = []
            sqlRows = []
            sqlSelectedRowIndex = nil
            setError("SQL Error: \(error.localizedDescription)")
        }
    }

    public func confirmPendingRawSQLAsync(biometricVerified: Bool = false) async {
        if pendingRawSafeMode?.action == "require_biometric" && !biometricVerified {
            setError("Biometric or device authentication is required by Guarded Safe Mode.")
            return
        }
        showRawSQLSafeModeModal = false
        let sql = pendingRawSQL
        pendingRawSQL = ""
        pendingRawSafeMode = nil
        guard !sql.isEmpty else { return }
        await runSQLTextAsync(sql, bypassSafeMode: true)
    }

    public func confirmCommitStagedAsync(biometricVerified: Bool = false) async {
        let handle = sessionHandle
        guard handle != 0, let tbl = activeTable else { return }
        if activeConnection?.readOnly == true {
            setError("Connection is Read-Only; committing staged writes is blocked.")
            return
        }
        let sm = activeConnection?.safeMode ?? "alert"
        let sc = activeTableSchemaName()
        let activeSc = activeTableSchema
        let sGen = sessionGeneration
        let opID = beginBackgroundOp("Committing changes…")
        defer { endBackgroundOp(opID) }

        let result: Result<Int, Error> = await Task.detached(priority: .userInitiated) {
            do {
                let affected = try QryBaseCore.commitStagedChecked(
                    handle: handle,
                    schema: sc,
                    table: tbl,
                    safeMode: sm,
                    confirmed: true,
                    biometricVerified: biometricVerified
                )
                return .success(affected)
            } catch {
                return .failure(error)
            }
        }.value

        guard sGen == sessionGeneration else { return }
        switch result {
        case .success(let affected):
            clearStagedUIState()
            showCommitPreviewModal = false
            previewPlan = nil
            evictCachedTable(schema: activeSc, table: tbl)
            await loadTableDataAsync(tbl, schema: activeSc)
            if !isErrorStatus {
                setStatus("Committed cleanly (\(affected) row(s) affected)")
            }
        case .failure(let error):
            setError("Commit failed: \(error.localizedDescription)")
        }
    }

    public func generateSQLBackupAsync(for conn: SavedConnectionItem, password: String = "") async throws -> String {
        let opID = beginBackgroundOp("Backing up \(conn.name)…")
        defer { endBackgroundOp(opID) }
        return try await Task.detached(priority: .userInitiated) {
            let handle: UInt64
            switch conn.engine.driverFamily {
            case .sqlite:
                let path = conn.sqlitePath ?? ":memory:"
                handle = try QryBaseCore.openSQLite(path: path, readOnly: path != ":memory:")
                if path == ":memory:" {
                    Self.seedSampleBillingDatabase(handle: handle)
                }
            case .postgres:
                handle = try QryBaseCore.openPostgres(
                    host: conn.host,
                    port: conn.port,
                    user: conn.username,
                    password: password,
                    database: conn.database,
                    tlsMode: conn.tlsMode,
                    caPemPath: conn.tlsCaPath ?? ""
                )
            case .mysql:
                handle = try QryBaseCore.openMySQL(
                    host: conn.host,
                    port: conn.port,
                    user: conn.username,
                    password: password,
                    database: conn.database,
                    tlsMode: conn.tlsMode,
                    caPemPath: conn.tlsCaPath ?? ""
                )
            case .redis, .kafka, .pluginPending:
                throw CoreError(message: "SQL dump backup is only supported for bundled SQL engines")
            }
            defer { QryBaseCore.closeSession(handle) }

            var allTables: [CoreTableInfo] = []
            if conn.engine.driverFamily == .postgres {
                let schemaNames = try QryBaseCore.listSchemas(handle: handle)
                let targets = schemaNames.isEmpty ? ["public"] : schemaNames
                for sc in targets {
                    let sch = try QryBaseCore.introspectSchema(handle: handle, schema: sc)
                    allTables.append(contentsOf: sch.tables)
                }
            } else {
                let sch = try QryBaseCore.introspectSchema(handle: handle, schema: conn.database)
                allTables = sch.tables
            }
            var lines: [String] = [
                "-- QryBase SQL Backup (\(conn.name))",
                "-- Generated by qrybase-core \(QryBaseCore.coreVersion())",
                "",
            ]
            let isMysql = conn.engine.driverFamily == .mysql
            let quoteId: (String) -> String = { raw in
                if isMysql {
                    return "`\(raw.replacingOccurrences(of: "`", with: "``"))`"
                }
                return "\"\(raw.replacingOccurrences(of: "\"", with: "\"\""))\""
            }
            for tbl in allTables {
                let qualified: String = {
                    if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                        return "\(quoteId(tbl.schema)).\(quoteId(tbl.name))"
                    }
                    return quoteId(tbl.name)
                }()
                let pkCols = tbl.columns.filter(\.is_primary_key)
                let inlinePK = pkCols.count == 1
                var defs = tbl.columns.map { col -> String in
                    var parts = [quoteId(col.name), col.data_type]
                    if inlinePK && col.is_primary_key { parts.append("PRIMARY KEY") }
                    if !col.nullable && !(inlinePK && col.is_primary_key) { parts.append("NOT NULL") }
                    return parts.joined(separator: " ")
                }
                if pkCols.count > 1 {
                    let pkList = pkCols.map { quoteId($0.name) }.joined(separator: ", ")
                    defs.append("PRIMARY KEY (\(pkList))")
                }
                let colDefs = defs.joined(separator: ", ")
                lines.append("-- Table: \(tbl.name)")
                if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                    lines.append("CREATE SCHEMA IF NOT EXISTS \(quoteId(tbl.schema));")
                    lines.append("SET search_path TO \(quoteId(tbl.schema));")
                }
                if !colDefs.isEmpty {
                    lines.append("CREATE TABLE IF NOT EXISTS \(qualified) (\(colDefs));")
                }
                let res = try QryBaseCore.executeQuery(handle: handle, sql: "SELECT * FROM \(qualified);", maxRows: 0)
                defer { QryBaseCore.freeCursor(res.result_handle) }
                let sqlInserts = try QryBaseCore.exportResult(
                    resultHandle: res.result_handle,
                    format: "sql",
                    table: tbl.name,
                    dialect: conn.dialect
                )
                if !sqlInserts.isEmpty {
                    lines.append(sqlInserts)
                }
                if conn.engine.driverFamily == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                    lines.append("RESET search_path;")
                }
            }
            return lines.joined(separator: "\n")
        }.value
    }
}
