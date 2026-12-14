import Darwin
import Foundation

/// Non-secret connection metadata exposed to user-configured Before / After hook scripts
/// as `QRYBASE_*` environment variables. Never includes database passwords or private keys.
public struct ConnectionScriptContext: Sendable {
    public let connectionID: String
    public let connectionName: String
    public let engine: String
    public let environment: String
    public let host: String
    public let port: UInt16
    public let database: String
    public let username: String

    public init(from item: SavedConnectionItem) {
        self.connectionID = item.id
        self.connectionName = item.name
        self.engine = item.engine.rawValue
        self.environment = item.environment.rawValue
        self.host = item.host
        self.port = item.port
        self.database = item.database
        self.username = item.username
    }

    public init(
        connectionID: String,
        connectionName: String,
        engine: String,
        environment: String,
        host: String,
        port: UInt16,
        database: String,
        username: String
    ) {
        self.connectionID = connectionID
        self.connectionName = connectionName
        self.engine = engine
        self.environment = environment
        self.host = host
        self.port = port
        self.database = database
        self.username = username
    }

    public func envDictionary(phase: String) -> [String: String] {
        [
            "QRYBASE_PHASE": phase,
            "QRYBASE_CONNECTION_ID": connectionID,
            "QRYBASE_CONNECTION_NAME": connectionName,
            "QRYBASE_ENGINE": engine,
            "QRYBASE_ENVIRONMENT": environment,
            "QRYBASE_HOST": host,
            "QRYBASE_PORT": String(port),
            "QRYBASE_DATABASE": database,
            "QRYBASE_USERNAME": username,
        ]
    }
}

/// Handle to an armed Post-Disconnect hook directory monitored by a detached Force-Quit watchdog.
public struct PostDisconnectHookHandle: Sendable, Equatable {
    public let hookDir: URL

    public init(hookDir: URL) {
        self.hookDir = hookDir
    }
}

/// Executes optional per-connection Before (pre-connect) and After (post-disconnect) shell scripts.
///
/// Guarantee: When a post-disconnect script is armed, a tiny detached POSIX watchdog monitors the
/// QryBase PID (`kill -0 $PID`) and atomically claims the `armed` marker (`mv armed running`) if
/// QryBase crashes or is Force-Quitted (`SIGKILL`), ensuring cleanup scripts (such as closing a
/// custom tunnel/port-forward) still execute reliably with zero duplicate runs.
public enum ConnectionScriptRunner {
    private static func hooksBaseDirectory() -> URL {
        FileManager.default.temporaryDirectory
            .appendingPathComponent("qrybase-hooks-\(getuid())", isDirectory: true)
    }

    private static func shellQuote(_ raw: String) -> String {
        "'" + raw.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    /// Execute a Before-Connect script synchronously off `@MainActor` with a hard timeout.
    public static func runPreConnectScript(
        _ rawScript: String,
        context: ConnectionScriptContext,
        timeoutSeconds: Int = 30
    ) throws {
        let script = rawScript.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !script.isEmpty else { return }

        #if os(macOS)
        let clampedTimeout = max(1, min(timeoutSeconds, 300))
        let baseDir = hooksBaseDirectory()
        try FileManager.default.createDirectory(
            at: baseDir,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        let workDir = baseDir.appendingPathComponent("pre-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(
            at: workDir,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        defer { try? FileManager.default.removeItem(at: workDir) }

        let scriptFile = workDir.appendingPathComponent("before.zsh")
        try (script + "\n").write(to: scriptFile, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptFile.path)

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/zsh")
        proc.arguments = ["-l", scriptFile.path]
        var env = ProcessInfo.processInfo.environment
        for (k, v) in context.envDictionary(phase: "pre_connect") {
            env[k] = v
        }
        proc.environment = env

        let outFileURL = workDir.appendingPathComponent("before.out")
        let errFileURL = workDir.appendingPathComponent("before.err")
        FileManager.default.createFile(atPath: outFileURL.path, contents: nil, attributes: [.posixPermissions: 0o600])
        FileManager.default.createFile(atPath: errFileURL.path, contents: nil, attributes: [.posixPermissions: 0o600])
        let outHandle = try FileHandle(forWritingTo: outFileURL)
        let errHandle = try FileHandle(forWritingTo: errFileURL)
        defer {
            try? outHandle.close()
            try? errHandle.close()
        }
        proc.standardOutput = outHandle
        proc.standardError = errHandle
        proc.standardInput = FileHandle.nullDevice

        let doneSem = DispatchSemaphore(value: 0)
        proc.terminationHandler = { _ in doneSem.signal() }

        try proc.run()
        let waitResult = doneSem.wait(timeout: .now() + .seconds(clampedTimeout))
        if waitResult == .timedOut {
            proc.terminate()
            if doneSem.wait(timeout: .now() + .seconds(2)) == .timedOut {
                _ = Darwin.kill(proc.processIdentifier, SIGKILL)
                _ = doneSem.wait(timeout: .now() + .seconds(1))
            }
            throw CoreError(
                code: "transport_failed",
                message: "Before-connect script timed out after \(clampedTimeout)s."
            )
        }

        if proc.terminationStatus != 0 {
            let errText = (try? String(contentsOf: errFileURL, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let outText = (try? String(contentsOf: outFileURL, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let detail = !errText.isEmpty ? errText : outText
            let snippet = detail.isEmpty ? "" : ": \(String(detail.prefix(240)))"
            throw CoreError(
                code: "transport_failed",
                message: "Before-connect script failed (exit \(proc.terminationStatus))\(snippet)"
            )
        }
        #else
        throw CoreError(code: "unsupported_feature", message: "Connection shell scripts are supported on macOS desktop only.")
        #endif
    }

    /// Arm an After-Disconnect script with a detached POSIX watchdog so it runs on normal close,
    /// disconnect, quit, OR Force Quit (`SIGKILL`).
    public static func armPostDisconnectScript(
        _ rawScript: String,
        context: ConnectionScriptContext,
        watchedPID: Int32 = ProcessInfo.processInfo.processIdentifier
    ) -> PostDisconnectHookHandle? {
        let script = rawScript.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !script.isEmpty else { return nil }

        #if os(macOS)
        do {
            let baseDir = hooksBaseDirectory()
            try FileManager.default.createDirectory(
                at: baseDir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            let hookDir = baseDir.appendingPathComponent("post-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(
                at: hookDir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )

            let userScriptURL = hookDir.appendingPathComponent("user_after.zsh")
            try (script + "\n").write(to: userScriptURL, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: userScriptURL.path)

            var exports: [String] = []
            for (k, v) in context.envDictionary(phase: "post_disconnect").sorted(by: { $0.key < $1.key }) where k != "QRYBASE_PHASE" {
                exports.append("export \(k)=\(shellQuote(v))")
            }
            let runnerScript = """
            #!/bin/sh
            \(exports.joined(separator: "\n"))
            export QRYBASE_PHASE="${QRYBASE_PHASE:-post_disconnect}"
            exec /bin/zsh -l \(shellQuote(userScriptURL.path))
            """
            let runnerURL = hookDir.appendingPathComponent("run_after.sh")
            try runnerScript.write(to: runnerURL, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: runnerURL.path)

            let armedURL = hookDir.appendingPathComponent("armed")
            FileManager.default.createFile(atPath: armedURL.path, contents: Data("1".utf8), attributes: [.posixPermissions: 0o600])

            let watchdogScript = """
            #!/bin/sh
            WATCH_PID=\(watchedPID)
            DIR=\(shellQuote(hookDir.path))
            while [ -f "$DIR/armed" ]; do
              if ! kill -0 "$WATCH_PID" 2>/dev/null; then
                if mv "$DIR/armed" "$DIR/running" 2>/dev/null; then
                  QRYBASE_PHASE="post_disconnect_force_quit" /bin/sh "$DIR/run_after.sh" >/dev/null 2>&1 || true
                  rm -rf "$DIR"
                fi
                exit 0
              fi
              sleep 0.35
            done
            exit 0
            """
            let watchdogURL = hookDir.appendingPathComponent("watchdog.sh")
            try watchdogScript.write(to: watchdogURL, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: watchdogURL.path)

            // Spawn detached background watchdog immune to SIGHUP / parent SIGKILL.
            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: "/usr/bin/nohup")
            proc.arguments = ["/bin/sh", watchdogURL.path]
            proc.standardInput = FileHandle.nullDevice
            proc.standardOutput = FileHandle.nullDevice
            proc.standardError = FileHandle.nullDevice
            try proc.run()

            return PostDisconnectHookHandle(hookDir: hookDir)
        } catch {
            return nil
        }
        #else
        return nil
        #endif
    }

    /// Atomically claim and execute an armed Post-Disconnect script (cancelling its watchdog cleanly).
    /// Safe to call multiple times: the atomic `rename(armed -> running)` ensures it runs at most once.
    public static func triggerPostDisconnect(
        hookDir: URL?,
        phase: String = "post_disconnect",
        waitTimeoutSeconds: Int = 0
    ) {
        guard let hookDir else { return }
        #if os(macOS)
        let armedPath = hookDir.appendingPathComponent("armed").path
        let runningPath = hookDir.appendingPathComponent("running").path
        // Atomic claim: if rename fails, either already ran or watchdog already claimed it.
        guard Darwin.rename(armedPath, runningPath) == 0 else { return }

        let runnerPath = hookDir.appendingPathComponent("run_after.sh").path
        let cleanupWrapper = """
        QRYBASE_PHASE=\(shellQuote(phase)) /bin/sh \(shellQuote(runnerPath)) >/dev/null 2>&1 || true
        rm -rf \(shellQuote(hookDir.path))
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/sh")
        proc.arguments = ["-c", cleanupWrapper]
        proc.standardInput = FileHandle.nullDevice
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice

        if waitTimeoutSeconds > 0 {
            let sem = DispatchSemaphore(value: 0)
            proc.terminationHandler = { _ in sem.signal() }
            do {
                try proc.run()
                _ = sem.wait(timeout: .now() + .seconds(waitTimeoutSeconds))
            } catch {
                try? FileManager.default.removeItem(at: hookDir)
            }
        } else {
            do {
                try proc.run()
            } catch {
                try? FileManager.default.removeItem(at: hookDir)
            }
        }
        #endif
    }
}
