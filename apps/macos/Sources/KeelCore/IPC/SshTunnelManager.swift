// Keel 远端 Linux 主机 SSH UDS 隧道管理器
// 通过 `ssh -N -o ExitOnForwardFailure=yes -L <local_sock>:<remote_sock> <ssh_host>` 转发远端 Unix Socket，
// 全程不开放任何本地或远端 TCP/UDP 端口，维持 0 监听端口安全基线。

import Foundation

/// SSH 隧道状态
public enum SshTunnelState: Sendable, Equatable {
    /// 未启用远程隧道（使用本机守护进程）
    case disconnected
    /// 正在建立 SSH 隧道
    case connecting(host: String)
    /// 隧道已就绪
    case connected(host: String, remoteSocketPath: String, localSocketPath: String)
    /// 隧道建立失败或意外断开
    case failed(String)
}

/// SSH 隧道配置
public struct SshRemoteProfile: Codable, Equatable, Sendable {
    public let sshHost: String
    public let remoteSocketPath: String

    public init(sshHost: String, remoteSocketPath: String) {
        self.sshHost = sshHost
        self.remoteSocketPath = remoteSocketPath
    }
}

/// SSH 隧道错误
public enum SshTunnelError: Error, LocalizedError, Sendable {
    /// 主机名或远端路径格式非法
    case invalidConfiguration(String)
    /// SSH 进程提前退出
    case processExited(code: Int32, stderr: String)
    /// 等待隧道本地 Socket 就绪超时
    case timeout(host: String, localSocketPath: String)

    public var errorDescription: String? {
        switch self {
        case .invalidConfiguration(let reason):
            return "SSH 隧道配置无效: \(reason)"
        case .processExited(let code, let stderr):
            let trimmed = stderr.trimmingCharacters(in: .whitespacesAndNewlines)
            return "SSH 隧道进程退出 (code=\(code))\(trimmed.isEmpty ? "" : ": \(trimmed)")"
        case .timeout(let host, let localPath):
            return "连接远程主机 \(host) 的 UDS 隧道超时（本地映射: \(localPath)）"
        }
    }
}

/// 远端 Linux `keel-daemon` SSH UDS 隧道生命周期管理器
public final class SshTunnelManager: @unchecked Sendable {
    private let lock = NSLock()
    private var process: Process?
    private var activeLocalSocketPath: String?
    private var _state: SshTunnelState = .disconnected
    private var stateHandler: (@Sendable (SshTunnelState) -> Void)?

    public init() {}

    deinit {
        stopTunnelSync()
    }

    /// 订阅隧道状态变化
    public func setStateHandler(_ handler: (@Sendable (SshTunnelState) -> Void)?) {
        lock.withLock {
            stateHandler = handler
        }
    }

    /// 当前隧道状态
    public var state: SshTunnelState {
        lock.withLock { _state }
    }

    /// 建立 SSH UDS 转发隧道，返回本机映射的临时 UDS Socket 路径
    public func startTunnel(
        sshHost: String,
        remoteSocketPath: String,
        timeoutSeconds: TimeInterval = 12.0
    ) async throws -> String {
        let host = sshHost.trimmingCharacters(in: .whitespacesAndNewlines)
        let remoteSock = remoteSocketPath.trimmingCharacters(in: .whitespacesAndNewlines)

        try validateParameter(host, fieldName: "SSH Host")
        try validateParameter(remoteSock, fieldName: "远端 Socket 路径")
        guard !host.hasPrefix("-") else {
            throw SshTunnelError.invalidConfiguration("SSH Host 不能以 '-' 开头")
        }

        // 先停止旧隧道，清理遗留 socket
        stopTunnelSync()

        let tunnelsDir = KeelPaths.remoteTunnelsDirectory
        try FileManager.default.createDirectory(
            at: tunnelsDir,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: NSNumber(value: 0o700)]
        )

        let sanitizedHost = host.map { ch -> Character in
            (ch.isLetter || ch.isNumber || ch == "-" || ch == "_") ? ch : "_"
        }
        let localSockURL = tunnelsDir.appendingPathComponent("remote-\(String(sanitizedHost)).sock")
        let localSockPath = localSockURL.path
        if FileManager.default.fileExists(atPath: localSockPath) {
            try? FileManager.default.removeItem(atPath: localSockPath)
        }

        updateState(.connecting(host: host))

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/ssh")
        proc.arguments = [
            "-N",
            "-o", "ExitOnForwardFailure=yes",
            "-o", "BatchMode=yes",
            "-o", "ConnectTimeout=10",
            "-o", "ServerAliveInterval=15",
            "-o", "ServerAliveCountMax=3",
            "-L", "\(localSockPath):\(remoteSock)",
            host,
        ]

        let stderrPipe = Pipe()
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = stderrPipe

        let stderrAccumulator = StderrAccumulator()
        stderrPipe.fileHandleForReading.readabilityHandler = { handle in
            let data = handle.availableData
            if !data.isEmpty {
                stderrAccumulator.append(data)
            }
        }

        proc.terminationHandler = { [weak self] terminated in
            stderrPipe.fileHandleForReading.readabilityHandler = nil
            guard let self else { return }
            let shouldNotify = self.lock.withLock { () -> Bool in
                guard self.process === terminated else { return false }
                self.process = nil
                return true
            }
            if shouldNotify {
                if let path = self.lock.withLock({ self.activeLocalSocketPath }) {
                    try? FileManager.default.removeItem(atPath: path)
                }
                let errText = stderrAccumulator.text()
                self.updateState(.failed("SSH 隧道断开 (exit=\(terminated.terminationStatus)) \(errText)"))
            }
        }

        do {
            try proc.run()
        } catch {
            updateState(.failed(error.localizedDescription))
            throw error
        }

        lock.withLock {
            self.process = proc
            self.activeLocalSocketPath = localSockPath
        }

        let deadline = Date().addingTimeInterval(timeoutSeconds)
        while Date() < deadline {
            if !proc.isRunning {
                let errText = stderrAccumulator.text()
                stopTunnelSync()
                let err = SshTunnelError.processExited(code: proc.terminationStatus, stderr: errText)
                updateState(.failed(err.localizedDescription))
                throw err
            }
            if DaemonLauncher.isSocketReachable(at: localSockPath) {
                updateState(.connected(host: host, remoteSocketPath: remoteSock, localSocketPath: localSockPath))
                return localSockPath
            }
            try await Task.sleep(nanoseconds: 100_000_000)
        }

        stopTunnelSync()
        let timeoutErr = SshTunnelError.timeout(host: host, localSocketPath: localSockPath)
        updateState(.failed(timeoutErr.localizedDescription))
        throw timeoutErr
    }

    /// 停止当前 SSH 隧道并切回断开状态
    public func stopTunnel() {
        stopTunnelSync()
        updateState(.disconnected)
    }

    private func stopTunnelSync() {
        let (proc, sockPath) = lock.withLock { () -> (Process?, String?) in
            let p = process
            let s = activeLocalSocketPath
            process = nil
            activeLocalSocketPath = nil
            return (p, s)
        }
        if let proc, proc.isRunning {
            proc.terminate()
        }
        if let sockPath, FileManager.default.fileExists(atPath: sockPath) {
            try? FileManager.default.removeItem(atPath: sockPath)
        }
    }

    private func validateParameter(_ value: String, fieldName: String) throws {
        guard !value.isEmpty else {
            throw SshTunnelError.invalidConfiguration("\(fieldName) 不能为空")
        }
        let invalidSet = CharacterSet.newlines.union(.controlCharacters)
        guard value.rangeOfCharacter(from: invalidSet) == nil else {
            throw SshTunnelError.invalidConfiguration("\(fieldName) 包含非法控制字符")
        }
    }

    private func updateState(_ newState: SshTunnelState) {
        let handler = lock.withLock { () -> (@Sendable (SshTunnelState) -> Void)? in
            _state = newState
            return stateHandler
        }
        handler?(newState)
    }
}

/// 线程安全累积 SSH stderr 输出
private final class StderrAccumulator: @unchecked Sendable {
    private let lock = NSLock()
    private var data = Data()

    func append(_ chunk: Data) {
        lock.withLock {
            if data.count < 16 * 1024 {
                data.append(chunk)
            }
        }
    }

    func text() -> String {
        lock.withLock {
            String(decoding: data, as: UTF8.self)
        }
    }
}
