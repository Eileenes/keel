// Keel 守护进程启动与探测器
// 严格遵守“关窗保活”原则：通过 posix_spawn + POSIX_SPAWN_SETSID 以脱离进程组与会话的方式启动 keel-daemon，
// 确保 KeelApp 退出或关闭主窗口时绝不会杀死后台守护进程与正在运行的 Agent。

import Darwin
import Foundation

/// 守护进程启动错误
public enum DaemonLauncherError: Error, LocalizedError, Sendable {
    /// 未在任何预期路径中找到 keel-daemon 可执行文件
    case binaryNotFound(searchedPaths: [String])
    /// posix_spawn 启动守护进程失败
    case spawnFailed(errnoValue: Int32, message: String)
    /// 守护进程启动后在超时时间内 UDS Socket 仍未就绪
    case socketReadyTimeout(socketPath: String, timeoutSeconds: TimeInterval)

    public var errorDescription: String? {
        switch self {
        case .binaryNotFound(let paths):
            return "未找到 keel-daemon 可执行文件，已检查路径: \(paths.joined(separator: ", "))"
        case .spawnFailed(let code, let msg):
            return "启动 keel-daemon 失败 (errno=\(code)): \(msg)"
        case .socketReadyTimeout(let sock, let sec):
            return "等待 keel-daemon Socket 就绪超时（\(Int(sec))s）: \(sock)"
        }
    }
}

/// 负责探测、定位并以脱离进程组方式拉起 `keel-daemon`
public enum DaemonLauncher {
    /// 检测目标 UDS Socket 是否已可连接
    public static func isSocketReachable(at socketPath: String) -> Bool {
        let fm = FileManager.default
        guard fm.fileExists(atPath: socketPath) else {
            return false
        }

        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        defer { Darwin.close(fd) }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let maxSunPathLen = MemoryLayout.size(ofValue: addr.sun_path)
        let pathBytes = Array(socketPath.utf8)
        guard pathBytes.count < maxSunPathLen else { return false }

        withUnsafeMutablePointer(to: &addr.sun_path) { sunPathPtr in
            let charPtr = UnsafeMutableRawPointer(sunPathPtr).assumingMemoryBound(to: CChar.self)
            for (index, byte) in pathBytes.enumerated() {
                charPtr[index] = CChar(bitPattern: byte)
            }
            charPtr[pathBytes.count] = 0
        }

        let result = withUnsafePointer(to: &addr) { addrPtr in
            addrPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.connect(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        return result == 0
    }

    /// 按优先级顺序定位 `keel-daemon` 可执行文件，并返回所有探测过的路径列表
    public static func locateDaemonBinary(
        bundleResourceURL: URL? = Bundle.main.resourceURL,
        environment: [String: String] = ProcessInfo.processInfo.environment,
        currentDirectoryPath: String = FileManager.default.currentDirectoryPath
    ) -> (executablePath: String?, searchedPaths: [String]) {
        let fm = FileManager.default
        var candidates: [String] = []

        // 1. App Bundle 内的 Contents/Resources/bin/keel-daemon
        if let resURL = bundleResourceURL {
            candidates.append(resURL.appendingPathComponent("bin/keel-daemon").path)
        }

        // 2. 环境变量 KEEL_DAEMON_BIN 显式指定路径
        if let envBin = environment["KEEL_DAEMON_BIN"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !envBin.isEmpty
        {
            candidates.append((envBin as NSString).expandingTildeInPath)
        }

        // 3. 开发态向上查找仓库根目录下的 target/release 与 target/debug
        var searchRoots: [URL] = [
            URL(fileURLWithPath: currentDirectoryPath, isDirectory: true),
            Bundle.main.bundleURL.deletingLastPathComponent(),
        ]
        if let execURL = Bundle.main.executableURL {
            searchRoots.append(execURL.deletingLastPathComponent())
        }

        var visitedDirs = Set<String>()
        for startDir in searchRoots {
            var cursor = startDir.standardizedFileURL
            for _ in 0..<8 {
                let path = cursor.path
                if visitedDirs.insert(path).inserted {
                    candidates.append(cursor.appendingPathComponent("target/release/keel-daemon").path)
                    candidates.append(cursor.appendingPathComponent("target/debug/keel-daemon").path)
                }
                let parent = cursor.deletingLastPathComponent()
                if parent.path == cursor.path { break }
                cursor = parent
            }
        }

        // 4. 系统 PATH 环境变量中的可执行文件
        if let pathEnv = environment["PATH"] {
            for dir in pathEnv.split(separator: ":") {
                let candidate = URL(fileURLWithPath: String(dir), isDirectory: true)
                    .appendingPathComponent("keel-daemon").path
                candidates.append(candidate)
            }
        }

        var deduplicated: [String] = []
        var seen = Set<String>()
        for path in candidates where seen.insert(path).inserted {
            deduplicated.append(path)
            if fm.isExecutableFile(atPath: path) {
                return (path, deduplicated)
            }
        }
        return (nil, deduplicated)
    }

    /// 确保本机 `keel-daemon` 正在运行；若未运行，则以脱离进程组（`setsid`）方式启动并等待 socket 就绪
    @discardableResult
    public static func ensureRunning(
        socketPath: String = KeelPaths.defaultSocketPath,
        timeoutSeconds: TimeInterval = 5.0
    ) async throws -> String {
        if isSocketReachable(at: socketPath) {
            return socketPath
        }

        let (binPath, searched) = locateDaemonBinary()
        guard let executablePath = binPath else {
            throw DaemonLauncherError.binaryNotFound(searchedPaths: searched)
        }

        try prepareRuntimeDirectories(socketPath: socketPath)
        try spawnDetachedDaemon(executablePath: executablePath, socketPath: socketPath)

        let deadline = Date().addingTimeInterval(timeoutSeconds)
        while Date() < deadline {
            if isSocketReachable(at: socketPath) {
                return socketPath
            }
            try await Task.sleep(nanoseconds: 50_000_000)
        }

        throw DaemonLauncherError.socketReadyTimeout(socketPath: socketPath, timeoutSeconds: timeoutSeconds)
    }

    /// 准备 Socket 所在目录与日志目录（权限严格设为 0700）
    private static func prepareRuntimeDirectories(socketPath: String) throws {
        let fm = FileManager.default
        let sockDir = URL(fileURLWithPath: socketPath).deletingLastPathComponent()
        if !fm.fileExists(atPath: sockDir.path) {
            try fm.createDirectory(
                at: sockDir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: NSNumber(value: 0o700)]
            )
        }

        let logDir = URL(fileURLWithPath: KeelPaths.daemonLogFilePath).deletingLastPathComponent()
        if !fm.fileExists(atPath: logDir.path) {
            try fm.createDirectory(
                at: logDir,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: NSNumber(value: 0o700)]
            )
        }
    }

    /// 使用 `posix_spawn` + `POSIX_SPAWN_SETSID` 启动完全脱离当前 GUI 应用会话的独立后台守护进程
    private static func spawnDetachedDaemon(executablePath: String, socketPath: String) throws {
        var attr: posix_spawnattr_t?
        posix_spawnattr_init(&attr)
        defer { posix_spawnattr_destroy(&attr) }

        // 关键保活标识：POSIX_SPAWN_SETSID 创建全新 Session 与 PGID，App 退出时不会向 daemon 发送 SIGHUP/SIGTERM
        let flags = Int16(POSIX_SPAWN_SETSID | POSIX_SPAWN_SETPGROUP)
        posix_spawnattr_setflags(&attr, flags)
        posix_spawnattr_setpgroup(&attr, 0)

        var fileActions: posix_spawn_file_actions_t?
        posix_spawn_file_actions_init(&fileActions)
        defer { posix_spawn_file_actions_destroy(&fileActions) }

        let logPath = KeelPaths.daemonLogFilePath
        posix_spawn_file_actions_addopen(&fileActions, STDIN_FILENO, "/dev/null", O_RDONLY, 0)
        posix_spawn_file_actions_addopen(
            &fileActions,
            STDOUT_FILENO,
            logPath,
            O_WRONLY | O_CREAT | O_APPEND,
            0o600
        )
        posix_spawn_file_actions_addopen(
            &fileActions,
            STDERR_FILENO,
            logPath,
            O_WRONLY | O_CREAT | O_APPEND,
            0o600
        )

        // 构造 argv（传入 --socket <socketPath>，若 daemon 优先读环境变量也同步注入 KEEL_SOCKET_PATH）
        let args = [executablePath, "--socket", socketPath]
        let cArgs = args.map { strdup($0) } + [nil]
        defer {
            for ptr in cArgs where ptr != nil {
                free(ptr)
            }
        }

        var envDict = ProcessInfo.processInfo.environment
        envDict["KEEL_SOCKET_PATH"] = socketPath
        let envStrings = envDict.map { "\($0.key)=\($0.value)" }
        let cEnv = envStrings.map { strdup($0) } + [nil]
        defer {
            for ptr in cEnv where ptr != nil {
                free(ptr)
            }
        }

        var childPid: pid_t = 0
        let spawnStatus = cArgs.withUnsafeBufferPointer { argsBuf in
            cEnv.withUnsafeBufferPointer { envBuf in
                posix_spawn(
                    &childPid,
                    executablePath,
                    &fileActions,
                    &attr,
                    UnsafeMutablePointer(mutating: argsBuf.baseAddress),
                    UnsafeMutablePointer(mutating: envBuf.baseAddress)
                )
            }
        }

        guard spawnStatus == 0 else {
            throw DaemonLauncherError.spawnFailed(
                errnoValue: spawnStatus,
                message: String(cString: strerror(spawnStatus))
            )
        }
    }
}
