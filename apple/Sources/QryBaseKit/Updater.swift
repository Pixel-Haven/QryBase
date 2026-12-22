import CryptoKit
import Foundation

public struct OtaUpdateArtifact: Codable, Equatable, Sendable {
    public let filename: String
    public let download_url: String
    public let sha256: String
    public let size_bytes: Int64
    public let size_human: String
    public let platform: String
    public let arch: String

    public init(
        filename: String,
        download_url: String,
        sha256: String,
        size_bytes: Int64,
        size_human: String,
        platform: String,
        arch: String
    ) {
        self.filename = filename
        self.download_url = download_url
        self.sha256 = sha256
        self.size_bytes = size_bytes
        self.size_human = size_human
        self.platform = platform
        self.arch = arch
    }
}

public struct OtaUpdateSignature: Codable, Equatable, Sendable {
    public let alg: String
    public let kid: String
    public let sig_b64: String

    public init(alg: String, kid: String, sig_b64: String) {
        self.alg = alg
        self.kid = kid
        self.sig_b64 = sig_b64
    }
}

public struct OtaUpdateCheckResponse: Codable, Equatable, Sendable {
    public let channel: String
    public let current_version: String
    public let latest_version: String
    public let build_number: Int
    public let commit: String
    public let built_at: String
    public let release_notes: String
    public let update_available: Bool
    public let updates_disabled: Bool?
    public let message: String?
    public let artifact: OtaUpdateArtifact?
    public let signature: OtaUpdateSignature?

    public init(
        channel: String,
        current_version: String,
        latest_version: String,
        build_number: Int,
        commit: String,
        built_at: String,
        release_notes: String,
        update_available: Bool,
        updates_disabled: Bool? = nil,
        message: String? = nil,
        artifact: OtaUpdateArtifact? = nil,
        signature: OtaUpdateSignature? = nil
    ) {
        self.channel = channel
        self.current_version = current_version
        self.latest_version = latest_version
        self.build_number = build_number
        self.commit = commit
        self.built_at = built_at
        self.release_notes = release_notes
        self.update_available = update_available
        self.updates_disabled = updates_disabled
        self.message = message
        self.artifact = artifact
        self.signature = signature
    }
}

public enum OtaUpdateStatus: Equatable, Sendable {
    case idle
    case checking
    case upToDate(version: String, build: Int)
    case disabled(String)
    case available(OtaUpdateCheckResponse, signatureVerified: Bool)
    case downloading(progress: Double, bytesReceived: Int64, totalBytes: Int64)
    case verifying(String)
    case readyToInstall(stagedAppURL: URL, version: String, build: Int)
    case failed(String)
}

private struct JWKSEntry: Codable {
    let kty: String
    let crv: String?
    let kid: String?
    let x: String?
}

private struct JWKSResponse: Codable {
    let keys: [JWKSEntry]
}

/// Native, clean-room OTA updater for QryBase macOS.
/// Dispatched strictly from the active QryBase server (`cloudOrigin/v2/updates/latest`) with:
/// - Ed25519 manifest signature verification against `<cloudOrigin>/v2/entitlement-keys`
/// - Streaming SHA-256 digest verification of the downloaded `.zip`
/// - `ditto` extraction preserving resource forks/signatures + `codesign --verify --deep --strict`
/// - Atomic bundle replacement and relaunch after QryBase exits cleanly
public enum QryBaseUpdater {
    public static var currentAppVersion: String {
        if let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String,
           !v.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return v
        }
        return QryBaseCore.coreVersion()
    }

    public static var currentAppBuild: Int {
        if let raw = Bundle.main.infoDictionary?["CFBundleVersion"] as? String,
           let parsed = Int(raw.trimmingCharacters(in: .whitespacesAndNewlines)),
           parsed > 0 {
            return parsed
        }
        return 1
    }

    public static var currentArch: String {
        #if arch(arm64)
        return "arm64"
        #else
        return "amd64"
        #endif
    }

    public static func canonicalSigningPayload(
        version: String,
        buildNumber: Int,
        artifact: OtaUpdateArtifact
    ) -> String {
        [
            "qrybase-update-v1",
            version,
            String(buildNumber),
            artifact.platform,
            artifact.arch,
            artifact.filename,
            artifact.sha256.lowercased(),
            artifact.download_url,
        ].joined(separator: "\n")
    }

    public static func base64URLDecode(_ input: String) -> Data? {
        var s = input
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        let rem = s.count % 4
        if rem > 0 {
            s += String(repeating: "=", count: 4 - rem)
        }
        return Data(base64Encoded: s)
    }

    public static func verifyEd25519Signature(
        response: OtaUpdateCheckResponse,
        publicKeyRaw: Data
    ) throws -> Bool {
        guard let sig = response.signature, let art = response.artifact else {
            return false
        }
        guard sig.alg == "Ed25519" else {
            throw CoreError(code: "crypto_failed", message: "Unsupported update signature algorithm: \(sig.alg)")
        }
        guard let sigBytes = base64URLDecode(sig.sig_b64) else {
            throw CoreError(code: "crypto_failed", message: "Malformed base64url update signature")
        }
        let pubKey = try Curve25519.Signing.PublicKey(rawRepresentation: publicKeyRaw)
        let payload = canonicalSigningPayload(
            version: response.latest_version,
            buildNumber: response.build_number,
            artifact: art
        )
        return pubKey.isValidSignature(sigBytes, for: Data(payload.utf8))
    }

    /// Check the configured QryBase server (`<serverOrigin>/v2/updates/latest`) for updates.
    public static func checkForUpdates(
        serverOrigin: String,
        currentVersion: String? = nil,
        currentBuild: Int? = nil
    ) async throws -> (response: OtaUpdateCheckResponse, signatureVerified: Bool) {
        guard let normalizedOrigin = validateUpdateOrigin(serverOrigin) else {
            throw CoreError(
                code: "invalid_origin",
                message: "Update server origin must use HTTPS (or loopback HTTP for local development)."
            )
        }
        let ver = currentVersion ?? currentAppVersion
        let bld = currentBuild ?? currentAppBuild
        guard var comps = URLComponents(string: "\(normalizedOrigin)/v2/updates/latest") else {
            throw CoreError(code: "invalid_origin", message: "Invalid update endpoint URL.")
        }
        comps.queryItems = [
            URLQueryItem(name: "platform", value: "macos"),
            URLQueryItem(name: "arch", value: currentArch),
            URLQueryItem(name: "channel", value: "stable"),
            URLQueryItem(name: "current", value: ver),
            URLQueryItem(name: "build", value: String(bld)),
        ]
        guard let url = comps.url else {
            throw CoreError(code: "invalid_origin", message: "Invalid update query URL.")
        }

        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 12)
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue("QryBase-macOS/\(ver)", forHTTPHeaderField: "User-Agent")

        let (data, httpResp) = try await URLSession.shared.data(for: req)
        guard let status = (httpResp as? HTTPURLResponse)?.statusCode else {
            throw CoreError(code: "transport_failed", message: "Invalid HTTP response from update server.")
        }
        guard (200...299).contains(status) else {
            throw CoreError(
                code: "transport_failed",
                message: "Update server returned HTTP \(status)."
            )
        }
        let decoded = try JSONDecoder().decode(OtaUpdateCheckResponse.self, from: data)

        // Cryptographically verify the server's Ed25519 signature against `<origin>/v2/entitlement-keys`.
        var sigVerified = false
        if let sig = decoded.signature, decoded.artifact != nil {
            guard let jwksURL = URL(string: "\(normalizedOrigin)/v2/entitlement-keys") else {
                throw CoreError(code: "crypto_failed", message: "Invalid JWKS endpoint URL.")
            }
            var jwksReq = URLRequest(url: jwksURL, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
            jwksReq.setValue("application/json", forHTTPHeaderField: "Accept")
            let (jwksData, jwksResp) = try await URLSession.shared.data(for: jwksReq)
            guard let jwksStatus = (jwksResp as? HTTPURLResponse)?.statusCode, (200...299).contains(jwksStatus) else {
                throw CoreError(code: "crypto_failed", message: "Failed to fetch server Ed25519 signing keys.")
            }
            let jwks = try JSONDecoder().decode(JWKSResponse.self, from: jwksData)
            guard let matchingKey = jwks.keys.first(where: { $0.kid == sig.kid && $0.kty == "OKP" && $0.crv == "Ed25519" }),
                  let xVal = matchingKey.x,
                  let pubRaw = base64URLDecode(xVal) else {
                throw CoreError(code: "crypto_failed", message: "Update signing key '\(sig.kid)' not found in server JWKS.")
            }
            let valid = try verifyEd25519Signature(response: decoded, publicKeyRaw: pubRaw)
            guard valid else {
                throw CoreError(code: "crypto_failed", message: "Update manifest Ed25519 signature verification failed!")
            }
            sigVerified = true
        }

        return (decoded, sigVerified)
    }

    /// Download the signed `.zip` archive, verify SHA-256 + `ditto` unpack + `codesign --verify --deep --strict`.
    public static func downloadAndStageUpdate(
        response: OtaUpdateCheckResponse,
        onProgress: @escaping @Sendable (Double, Int64, Int64) -> Void,
        onStage: @escaping @Sendable (String) -> Void
    ) async throws -> URL {
        guard let artifact = response.artifact else {
            throw CoreError(code: "not_found", message: "Update manifest does not contain an artifact for this Mac.")
        }
        guard let downloadURL = URL(string: artifact.download_url),
              validateUpdateOrigin(artifact.download_url) != nil else {
            throw CoreError(code: "invalid_origin", message: "Refused insecure update download URL.")
        }
        guard artifact.filename.lowercased().hasSuffix(".zip") else {
            throw CoreError(code: "unsupported_feature", message: "Expected macOS .zip update archive, got \(artifact.filename).")
        }
        let expectedHash = artifact.sha256.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard expectedHash.count == 64 else {
            throw CoreError(code: "crypto_failed", message: "Update manifest is missing a valid SHA-256 checksum.")
        }

        let stagingRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("QryBaseUpdate-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(
            at: stagingRoot,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )

        let zipPath = stagingRoot.appendingPathComponent("QryBase-update.zip")
        let extractDir = stagingRoot.appendingPathComponent("extracted", isDirectory: true)

        do {
            try FileManager.default.createDirectory(at: extractDir, withIntermediateDirectories: true)

            var req = URLRequest(url: downloadURL, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 120)
            req.setValue("QryBase-macOS/\(currentAppVersion)", forHTTPHeaderField: "User-Agent")

            let (bytesStream, httpResp) = try await URLSession.shared.bytes(for: req)
            guard let status = (httpResp as? HTTPURLResponse)?.statusCode, (200...299).contains(status) else {
                let code = (httpResp as? HTTPURLResponse)?.statusCode ?? 0
                throw CoreError(code: "transport_failed", message: "Download failed with HTTP \(code).")
            }

            let expectedTotal = max(httpResp.expectedContentLength, artifact.size_bytes)
            FileManager.default.createFile(atPath: zipPath.path, contents: nil, attributes: [.posixPermissions: 0o600])
            let fileHandle = try FileHandle(forWritingTo: zipPath)
            defer { try? fileHandle.close() }

            var hasher = SHA256()
            var buffer = Data()
            buffer.reserveCapacity(65_536)
            var received: Int64 = 0
            var lastReportedBytes: Int64 = 0

            for try await byte in bytesStream {
                buffer.append(byte)
                if buffer.count >= 65_536 {
                    try fileHandle.write(contentsOf: buffer)
                    hasher.update(data: buffer)
                    received += Int64(buffer.count)
                    buffer.removeAll(keepingCapacity: true)
                    if received - lastReportedBytes >= 131_072 {
                        lastReportedBytes = received
                        let frac = expectedTotal > 0 ? min(1.0, Double(received) / Double(expectedTotal)) : 0
                        onProgress(frac, received, expectedTotal)
                    }
                }
            }
            if !buffer.isEmpty {
                try fileHandle.write(contentsOf: buffer)
                hasher.update(data: buffer)
                received += Int64(buffer.count)
                buffer.removeAll()
            }
            try fileHandle.synchronize()
            onProgress(1.0, received, max(received, expectedTotal))

            onStage("Verifying SHA-256 checksum…")
            let digestHex = hasher.finalize().map { String(format: "%02x", $0) }.joined()
            guard digestHex == expectedHash else {
                throw CoreError(
                    code: "crypto_failed",
                    message: "SHA-256 checksum mismatch! Expected \(expectedHash.prefix(16))…, got \(digestHex.prefix(16))…."
                )
            }

            onStage("Extracting verified app bundle…")
            #if os(macOS)
            try runSyncProcess("/usr/bin/ditto", arguments: ["-xk", zipPath.path, extractDir.path])

            let appURL = try locateAppBundle(in: extractDir)

            // Verify bundle identifier matches dev.qrybase.app
            let plistURL = appURL.appendingPathComponent("Contents/Info.plist")
            guard let plistData = try? Data(contentsOf: plistURL),
                  let plist = try? PropertyListSerialization.propertyList(from: plistData, format: nil) as? [String: Any],
                  let bundleID = plist["CFBundleIdentifier"] as? String,
                  bundleID == "dev.qrybase.app" else {
                throw CoreError(code: "crypto_failed", message: "Extracted bundle does not match identifier dev.qrybase.app.")
            }

            onStage("Verifying macOS code signature…")
            try runSyncProcess("/usr/bin/codesign", arguments: ["--verify", "--deep", "--strict", appURL.path])

            return appURL
            #else
            throw CoreError(code: "unsupported_feature", message: "In-app bundle replacement is supported on macOS only.")
            #endif
        } catch {
            try? FileManager.default.removeItem(at: stagingRoot)
            throw error
        }
    }

    /// Spawn a detached atomic swap helper that replaces the running `QryBase.app` once this process exits and relaunches it.
    public static func launchAtomicSwapAndRelaunch(
        stagedAppURL: URL,
        targetAppURL: URL? = nil
    ) throws {
        #if os(macOS)
        let target = targetAppURL ?? Bundle.main.bundleURL
        guard target.pathExtension.lowercased() == "app" else {
            throw CoreError(
                code: "unsupported_feature",
                message: "In-place OTA swap is available when running QryBase.app (downloaded build is ready at \(stagedAppURL.path))."
            )
        }
        let pid = ProcessInfo.processInfo.processIdentifier
        let stagingRoot = stagedAppURL.deletingLastPathComponent().deletingLastPathComponent()
        let scriptURL = stagingRoot.appendingPathComponent("apply_ota_update.sh")
        let targetParent = target.deletingLastPathComponent()
        let stagedCopyPath = targetParent.appendingPathComponent(".\(target.lastPathComponent).ota-new").path
        let backupPath = targetParent.appendingPathComponent(".\(target.lastPathComponent).ota-backup").path
        let logsDir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Logs/QryBase", isDirectory: true)
        try? FileManager.default.createDirectory(at: logsDir, withIntermediateDirectories: true)
        let logPath = logsDir.appendingPathComponent("ota-update.log").path

        let script = """
        #!/bin/sh
        set -eu
        OLD_PID=\(pid)
        STAGED=\(shellQuote(stagedAppURL.path))
        TARGET=\(shellQuote(target.path))
        NEW_STAGE=\(shellQuote(stagedCopyPath))
        BACKUP=\(shellQuote(backupPath))
        STAGE_ROOT=\(shellQuote(stagingRoot.path))
        LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

        log() {
          printf '[%s] %s\\n' "$(/bin/date -u '+%Y-%m-%dT%H:%M:%SZ')" "$1"
        }

        log "Starting OTA swap: OLD_PID=$OLD_PID STAGED=$STAGED TARGET=$TARGET"

        i=0
        while kill -0 "$OLD_PID" 2>/dev/null; do
          i=$((i + 1))
          if [ "$i" -eq 50 ]; then
            COMM="$(/bin/ps -p "$OLD_PID" -o comm= 2>/dev/null || true)"
            case "$COMM" in
              *QryBase*)
                log "Old PID $OLD_PID still alive after 10s; sending SIGTERM"
                kill -TERM "$OLD_PID" 2>/dev/null || true
                ;;
            esac
          elif [ "$i" -ge 75 ]; then
            COMM="$(/bin/ps -p "$OLD_PID" -o comm= 2>/dev/null || true)"
            case "$COMM" in
              *QryBase*)
                log "Old PID $OLD_PID still alive after 15s; sending SIGKILL"
                kill -KILL "$OLD_PID" 2>/dev/null || true
                sleep 0.5
                ;;
            esac
            break
          fi
          sleep 0.2
        done

        if [ ! -d "$STAGED" ] || [ ! -f "$STAGED/Contents/Info.plist" ]; then
          log "ERROR: Staged app missing or incomplete at $STAGED"
          exit 1
        fi

        rm -rf "$NEW_STAGE" "$BACKUP"
        log "Copying verified bundle into target volume via ditto"
        if ! /usr/bin/ditto "$STAGED" "$NEW_STAGE"; then
          log "ERROR: ditto failed; aborting without modifying $TARGET"
          rm -rf "$NEW_STAGE"
          exit 1
        fi

        if [ ! -f "$NEW_STAGE/Contents/Info.plist" ] || ! /usr/bin/codesign --verify --deep --strict "$NEW_STAGE"; then
          log "ERROR: Post-copy bundle integrity verification failed; aborting"
          rm -rf "$NEW_STAGE"
          exit 1
        fi

        /usr/bin/xattr -dr com.apple.quarantine "$NEW_STAGE" 2>/dev/null || true

        log "Performing same-volume atomic swap"
        if [ -e "$TARGET" ]; then
          mv "$TARGET" "$BACKUP"
        fi
        if mv "$NEW_STAGE" "$TARGET"; then
          rm -rf "$BACKUP"
          log "Swap succeeded; refreshing LaunchServices registration"
          if [ -x "$LSREGISTER" ]; then
            "$LSREGISTER" -f "$TARGET" 2>/dev/null || true
          fi
          launched=0
          for attempt in 1 2 3; do
            if /usr/bin/open -n "$TARGET"; then
              launched=1
              log "Relaunched $TARGET on attempt $attempt"
              break
            fi
            log "open -n failed on attempt $attempt; retrying"
            sleep 0.5
          done
          rm -rf "$STAGE_ROOT" 2>/dev/null || true
          if [ "$launched" -ne 1 ]; then
            log "ERROR: Could not relaunch $TARGET after 3 attempts"
            exit 1
          fi
        else
          log "ERROR: Atomic rename into $TARGET failed; restoring backup"
          if [ -e "$BACKUP" ] && [ ! -e "$TARGET" ]; then
            mv "$BACKUP" "$TARGET" || true
          fi
          rm -rf "$NEW_STAGE"
          exit 1
        fi
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        let parentDir = targetParent.path
        if FileManager.default.isWritableFile(atPath: parentDir) {
            let launcher = Process()
            launcher.executableURL = URL(fileURLWithPath: "/bin/sh")
            launcher.arguments = [
                "-c",
                "nohup /bin/sh \"$1\" </dev/null >>\"$2\" 2>&1 &",
                "qrybase-ota-launcher",
                scriptURL.path,
                logPath,
            ]
            launcher.standardInput = FileHandle.nullDevice
            launcher.standardOutput = FileHandle.nullDevice
            launcher.standardError = FileHandle.nullDevice
            try launcher.run()
            launcher.waitUntilExit()
        } else {
            // Target directory (e.g. root-owned /Applications) requires standard macOS administrator authorization.
            let appleScript = "do shell script \"nohup /bin/sh \" & quoted form of \(appleScriptQuote(scriptURL.path)) & \" </dev/null >>\" & quoted form of \(appleScriptQuote(logPath)) & \" 2>&1 &\" with administrator privileges"
            try runSyncProcess("/usr/bin/osascript", arguments: ["-e", appleScript])
        }
        #else
        throw CoreError(code: "unsupported_feature", message: "In-app OTA replacement is only supported on macOS.")
        #endif
    }

    private static func validateUpdateOrigin(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: trimmed),
              let scheme = url.scheme?.lowercased(),
              let host = url.host?.lowercased(), !host.isEmpty else { return nil }
        if scheme == "https" {
            return trimmed.hasSuffix("/") ? String(trimmed.dropLast()) : trimmed
        }
        if scheme == "http" && (host == "127.0.0.1" || host == "localhost" || host == "::1") {
            return trimmed.hasSuffix("/") ? String(trimmed.dropLast()) : trimmed
        }
        return nil
    }

    private static func locateAppBundle(in dir: URL) throws -> URL {
        let direct = dir.appendingPathComponent("QryBase.app")
        if FileManager.default.fileExists(atPath: direct.path) {
            return direct
        }
        if let items = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil),
           let found = items.first(where: { $0.pathExtension.lowercased() == "app" }) {
            return found
        }
        throw CoreError(code: "not_found", message: "QryBase.app was not found inside the downloaded update archive.")
    }

    #if os(macOS)
    private static func runSyncProcess(_ executable: String, arguments: [String]) throws {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: executable)
        proc.arguments = arguments
        let errPipe = Pipe()
        proc.standardError = errPipe
        proc.standardOutput = FileHandle.nullDevice
        try proc.run()
        proc.waitUntilExit()
        if proc.terminationStatus != 0 {
            let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
            let errStr = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            throw CoreError(
                code: "internal",
                message: errStr.isEmpty ? "\(executable) exited with status \(proc.terminationStatus)" : errStr
            )
        }
    }
    #endif

    private static func shellQuote(_ s: String) -> String {
        "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    private static func appleScriptQuote(_ s: String) -> String {
        let escaped = s
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
        return "\"\(escaped)\""
    }
}
