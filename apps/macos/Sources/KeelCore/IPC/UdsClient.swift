// Keel AF_UNIX Unix Domain Socket 异步多路复用客户端
// 严格遵循零端口安全原则：本机仅通过 AF_UNIX UDS 与 keel-daemon 通信，绝不监听或连接任何 TCP/UDP 端口

import Darwin
import Foundation

/// Keel 路径与环境变量约定
public enum KeelPaths {
    /// 获取默认或环境变量覆盖的 UDS Socket 路径
    /// 默认路径：`~/Library/Application Support/Keel/keel.sock`
    public static var defaultSocketPath: String {
        if let override = ProcessInfo.processInfo.environment["KEEL_SOCKET_PATH"]?
            .trimmingCharacters(in: .whitespacesAndNewlines),
            !override.isEmpty
        {
            return (override as NSString).expandingTildeInPath
        }
        let appSupport = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Keel", isDirectory: true)
        return appSupport.appendingPathComponent("keel.sock").path
    }

    /// 守护进程日志目录路径
    public static var daemonLogFilePath: String {
        let logsDir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Logs/Keel", isDirectory: true)
        return logsDir.appendingPathComponent("keel-daemon.log").path
    }

    /// 远端 SSH 隧道本地 Socket 存放目录
    public static var remoteTunnelsDirectory: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Keel/tunnels", isDirectory: true)
    }
}

/// UDS 连接状态
public enum UdsConnectionState: Sendable, Equatable {
    /// 未连接
    case disconnected
    /// 正在建立连接
    case connecting
    /// 已连接就绪
    case connected(socketPath: String)
    /// 断线重连退避中
    case reconnecting(attempt: Int, reason: String)
}

/// UDS 客户端错误
public enum UdsClientError: Error, LocalizedError, Sendable {
    /// Socket 路径过长，超出 sockaddr_un.sun_path 限制
    case socketPathTooLong(String)
    /// 系统 socket 调用失败
    case systemCallFailed(operation: String, errnoValue: Int32, message: String)
    /// 当前未连接到守护进程
    case notConnected
    /// 在等待 RPC 响应期间连接断开
    case disconnectedDuringCall
    /// JSON-RPC 请求超时
    case timeout(method: String, seconds: TimeInterval)
    /// 响应缺少预期结果
    case invalidResponse(String)
    /// 帧编码或解码失败
    case frameError(FrameError)

    public var errorDescription: String? {
        switch self {
        case .socketPathTooLong(let path):
            return "UDS Socket 路径过长（超过系统限制）: \(path)"
        case .systemCallFailed(let op, let code, let msg):
            return "UDS 系统调用 \(op) 失败 (errno=\(code)): \(msg)"
        case .notConnected:
            return "尚未连接到 keel-daemon"
        case .disconnectedDuringCall:
            return "等待 RPC 响应期间与 keel-daemon 断开连接"
        case .timeout(let method, let seconds):
            return "RPC 方法 \(method) 调用超时（\(Int(seconds))s）"
        case .invalidResponse(let detail):
            return "无效的 JSON-RPC 响应: \(detail)"
        case .frameError(let err):
            return err.localizedDescription
        }
    }
}

/// 基于 Darwin `AF_UNIX` + `DispatchSource` 的高并发异步多路复用客户端
public final class UdsClient: @unchecked Sendable {
    private struct PendingRequest {
        let method: String
        let continuation: CheckedContinuation<JSONValue, Error>
        let timeoutWorkItem: DispatchWorkItem
    }

    private let ioQueue = DispatchQueue(label: "dev.keel.uds.io", qos: .userInitiated)
    private let callbackLock = NSLock()

    // 受 callbackLock 保护的外部回调
    private var _ptyOutputHandler: (@Sendable (UInt32, Data) -> Void)?
    private var _eventHandler: (@Sendable (RpcNotification) -> Void)?
    private var _connectionStateHandler: (@Sendable (UdsConnectionState) -> Void)?

    // 仅允许在 ioQueue 上访问的连接与流状态
    private var socketPath: String
    private var autoReconnect: Bool = true
    private var manuallyStopped: Bool = false
    private var fd: Int32 = -1
    private var readSource: DispatchSourceRead?
    private var writeSource: DispatchSourceWrite?
    private var isWriteSourceResumed: Bool = false
    private var heartbeatTimer: DispatchSourceTimer?
    private var reconnectWorkItem: DispatchWorkItem?
    private var reconnectAttempt: Int = 0

    private var decoder = FrameDecoder()
    private var outboundBuffer = Data()
    private var outboundOffset = 0
    private var nextRpcNumber: Int64 = 1
    private var pendingRequests: [RpcId: PendingRequest] = [:]
    private var currentState: UdsConnectionState = .disconnected

    /// 创建 UDS 客户端实例
    public init(socketPath: String = KeelPaths.defaultSocketPath) {
        self.socketPath = socketPath
    }

    deinit {
        let currentFd = fd
        // 清理仅做兜底关闭；正常生命周期应显式调用 disconnect()
        if currentFd >= 0 {
            Darwin.close(currentFd)
        }
    }

    // MARK: - 回调注册

    /// 设置伪终端输出字节流回调（`0x02 PtyOutput`）
    public func setPtyOutputHandler(_ handler: (@Sendable (UInt32, Data) -> Void)?) {
        callbackLock.withLock {
            _ptyOutputHandler = handler
        }
    }

    /// 设置服务端主动推送事件回调（`event.*`）
    public func setEventHandler(_ handler: (@Sendable (RpcNotification) -> Void)?) {
        callbackLock.withLock {
            _eventHandler = handler
        }
    }

    /// 设置连接状态变更回调
    public func setConnectionStateHandler(_ handler: (@Sendable (UdsConnectionState) -> Void)?) {
        callbackLock.withLock {
            _connectionStateHandler = handler
        }
    }

    /// 查询当前 Socket 路径
    public func currentSocketPath() -> String {
        ioQueue.sync { socketPath }
    }

    /// 查询当前连接状态
    public func connectionState() -> UdsConnectionState {
        ioQueue.sync { currentState }
    }

    // MARK: - 连接与生命周期

    /// 建立到 `keel-daemon` 的 UDS 连接
    public func connect(autoReconnect: Bool = true) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            ioQueue.async { [self] in
                self.autoReconnect = autoReconnect
                self.manuallyStopped = false
                self.reconnectWorkItem?.cancel()
                self.reconnectWorkItem = nil

                if case .connected(let existingPath) = self.currentState, existingPath == self.socketPath, self.fd >= 0 {
                    continuation.resume()
                    return
                }

                do {
                    try self.openSocketAndStartSources()
                    continuation.resume()
                } catch {
                    self.updateState(.disconnected)
                    if autoReconnect && !self.manuallyStopped {
                        self.scheduleReconnect(reason: error.localizedDescription)
                    }
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    /// 切换 Socket 路径并重新连接（用于切入/切出 SSH 远端隧道）
    public func switchSocketPath(_ newPath: String) async throws {
        await disconnect(disableAutoReconnect: false)
        ioQueue.sync {
            self.socketPath = newPath
            self.reconnectAttempt = 0
        }
        try await connect(autoReconnect: true)
    }

    /// 主动断开连接并清理读写源
    public func disconnect(disableAutoReconnect: Bool = true) async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            ioQueue.async { [self] in
                if disableAutoReconnect {
                    self.manuallyStopped = true
                    self.autoReconnect = false
                }
                self.reconnectWorkItem?.cancel()
                self.reconnectWorkItem = nil
                self.teardownConnection(error: UdsClientError.disconnectedDuringCall)
                self.updateState(.disconnected)
                continuation.resume()
            }
        }
    }

    // MARK: - 发送数据帧

    /// 发送伪终端输入字节（`0x03 PtyInput`）
    public func sendPtyInput(streamId: UInt32, data: Data) {
        guard !data.isEmpty else { return }
        ioQueue.async { [self] in
            guard self.fd >= 0 else { return }
            do {
                let frame = try Frame.ptyInput(streamId: streamId, data: data)
                try self.enqueueFrameOnIoQueue(frame)
            } catch {
                // 超出 1 MiB 时自动分片发送（每片最大 512 KiB），防止大段粘贴被拒绝
                let chunkSize = 512 * 1024
                var offset = data.startIndex
                while offset < data.endIndex {
                    let end = min(offset + chunkSize, data.endIndex)
                    let slice = Data(data[offset..<end])
                    if let chunkFrame = try? Frame.ptyInput(streamId: streamId, data: slice) {
                        try? self.enqueueFrameOnIoQueue(chunkFrame)
                    }
                    offset = end
                }
            }
        }
    }

    /// 发送伪终端尺寸变更（`0x04 PtyResize`）
    public func sendPtyResize(streamId: UInt32, cols: UInt16, rows: UInt16) {
        guard cols > 0, rows > 0 else { return }
        ioQueue.async { [self] in
            guard self.fd >= 0 else { return }
            let frame = Frame.ptyResize(streamId: streamId, cols: cols, rows: rows)
            try? self.enqueueFrameOnIoQueue(frame)
        }
    }

    /// 主动发送一次心跳帧（`0x05 Heartbeat`）
    public func sendHeartbeat() {
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000.0))
        ioQueue.async { [self] in
            guard self.fd >= 0 else { return }
            let frame = Frame.heartbeat(timestampMs: nowMs)
            try? self.enqueueFrameOnIoQueue(frame)
        }
    }

    // MARK: - JSON-RPC 调用

    /// 发起通用 JSON-RPC 2.0 请求并异步等待对应 `id` 的响应
    public func call(
        method: String,
        params: JSONValue? = nil,
        timeoutSeconds: TimeInterval = 30.0
    ) async throws -> JSONValue {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<JSONValue, Error>) in
            ioQueue.async { [self] in
                guard self.fd >= 0 else {
                    continuation.resume(throwing: UdsClientError.notConnected)
                    return
                }

                let rpcId = RpcId.number(self.nextRpcNumber)
                self.nextRpcNumber += 1

                let request = RpcRequest(id: rpcId, method: method, params: params)
                let frame: Frame
                do {
                    frame = try Frame.rpcJson(streamId: 0, value: request)
                } catch let frameErr as FrameError {
                    continuation.resume(throwing: UdsClientError.frameError(frameErr))
                    return
                } catch {
                    continuation.resume(throwing: error)
                    return
                }

                let timeoutItem = DispatchWorkItem { [weak self] in
                    guard let self else { return }
                    guard let pending = self.pendingRequests.removeValue(forKey: rpcId) else { return }
                    pending.continuation.resume(
                        throwing: UdsClientError.timeout(method: pending.method, seconds: timeoutSeconds)
                    )
                }
                self.pendingRequests[rpcId] = PendingRequest(
                    method: method,
                    continuation: continuation,
                    timeoutWorkItem: timeoutItem
                )
                self.ioQueue.asyncAfter(deadline: .now() + timeoutSeconds, execute: timeoutItem)

                do {
                    try self.enqueueFrameOnIoQueue(frame)
                } catch {
                    if let pending = self.pendingRequests.removeValue(forKey: rpcId) {
                        pending.timeoutWorkItem.cancel()
                        pending.continuation.resume(throwing: error)
                    }
                }
            }
        }
    }

    /// 发起 JSON-RPC 请求并将结果直接解码为强类型模型
    public func callDecodable<T: Decodable>(
        method: String,
        params: JSONValue? = nil,
        as type: T.Type = T.self,
        timeoutSeconds: TimeInterval = 30.0
    ) async throws -> T {
        let value = try await call(method: method, params: params, timeoutSeconds: timeoutSeconds)
        return try value.decode(T.self)
    }

    // MARK: - 常用业务 RPC 便捷封装

    public func ping() async throws -> JSONValue {
        try await call(method: RpcConstants.Method.daemonPing)
    }

    public func daemonInfo() async throws -> DaemonInfo {
        try await callDecodable(method: RpcConstants.Method.daemonInfo, as: DaemonInfo.self)
    }

    /// 探测本机已安装及 `.keel.toml` 自定义配置的可用 Agent 列表
    public func availableAgents(repoId: String? = nil) async throws -> [AvailableAgentInfo] {
        var params: JSONValue? = nil
        if let repoId, !repoId.isEmpty {
            params = .object(["repo_id": .string(repoId)])
        }
        let value = try await call(method: RpcConstants.Method.daemonAvailableAgents, params: params)
        if let agents = value.objectValue?["agents"] {
            return try agents.decode([AvailableAgentInfo].self)
        }
        return try value.decode([AvailableAgentInfo].self)
    }

    public func listRepos() async throws -> [Repo] {
        let value = try await call(method: RpcConstants.Method.repoList)
        if let reposValue = value.objectValue?["repos"] {
            return try reposValue.decode([Repo].self)
        }
        return try value.decode([Repo].self)
    }

    public func addRepo(rootPath: String, name: String? = nil, defaultBranch: String? = nil) async throws -> Repo {
        var obj: [String: JSONValue] = ["root_path": .string(rootPath)]
        if let name, !name.isEmpty {
            obj["name"] = .string(name)
        }
        if let defaultBranch, !defaultBranch.isEmpty {
            obj["default_branch"] = .string(defaultBranch)
        }
        let value = try await call(method: RpcConstants.Method.repoAdd, params: .object(obj))
        if let repoVal = value.objectValue?["repo"] {
            return try repoVal.decode(Repo.self)
        }
        return try value.decode(Repo.self)
    }

    public func listWorktrees(repoId: String? = nil) async throws -> [WorktreeBundle] {
        var params: JSONValue? = nil
        if let repoId {
            params = .object(["repo_id": .string(repoId)])
        }
        let value = try await call(method: RpcConstants.Method.worktreeList, params: params)
        if let items = value.objectValue?["worktrees"] {
            return try items.decode([WorktreeBundle].self)
        }
        return try value.decode([WorktreeBundle].self)
    }

    public func createWorktree(repoId: String, name: String, baseRef: String? = nil) async throws -> Worktree {
        var obj: [String: JSONValue] = [
            "repo_id": .string(repoId),
            "name": .string(name),
        ]
        if let baseRef, !baseRef.isEmpty {
            obj["base_ref"] = .string(baseRef)
        }
        let value = try await call(method: RpcConstants.Method.worktreeCreate, params: .object(obj))
        if let wt = value.objectValue?["worktree"] {
            return try wt.decode(Worktree.self)
        }
        return try value.decode(Worktree.self)
    }

    /// 归档并清理 Worktree，参数命名与 Rust `worktree.archive` 契约完全对齐
    public func archiveWorktree(
        worktreeId: String,
        forceKillPgid: Bool = true,
        deleteBranch: Bool = false
    ) async throws {
        _ = try await call(
            method: RpcConstants.Method.worktreeArchive,
            params: .object([
                "worktree_id": .string(worktreeId),
                "force_kill_pgid": .bool(forceKillPgid),
                "delete_branch": .bool(deleteBranch),
            ])
        )
    }

    /// 扫描跨 Worktree 同文件修改冲突雷达
    public func conflictRadar(repoId: String? = nil) async throws -> [ConflictRadarReport] {
        var params: JSONValue? = nil
        if let repoId, !repoId.isEmpty {
            params = .object(["repo_id": .string(repoId)])
        }
        let value = try await call(method: RpcConstants.Method.worktreeConflictRadar, params: params)
        if let reports = value.objectValue?["reports"] {
            return try reports.decode([ConflictRadarReport].self)
        }
        return try value.decode([ConflictRadarReport].self)
    }

    /// 安全同步 Worktree 基准分支（遇到冲突由服务端自动执行 `--abort` 回滚保持干净）
    public func syncWorktreeBase(
        worktreeId: String,
        strategy: SyncStrategy = .rebase
    ) async throws -> WorktreeSyncResult {
        try await callDecodable(
            method: RpcConstants.Method.worktreeSyncBase,
            params: .object([
                "worktree_id": .string(worktreeId),
                "strategy": .string(strategy.rawValue),
            ]),
            as: WorktreeSyncResult.self
        )
    }

    /// 一键安全推送分支（`--force-with-lease`）并创建 GitHub PR
    public func createPullRequest(
        worktreeId: String,
        title: String? = nil,
        body: String? = nil,
        draft: Bool = false,
        pushFirst: Bool = true,
        remote: String? = nil
    ) async throws -> PrCreateResult {
        var obj: [String: JSONValue] = [
            "worktree_id": .string(worktreeId),
            "draft": .bool(draft),
            "push_first": .bool(pushFirst),
        ]
        if let title, !title.isEmpty {
            obj["title"] = .string(title)
        }
        if let body, !body.isEmpty {
            obj["body"] = .string(body)
        }
        if let remote, !remote.isEmpty {
            obj["remote"] = .string(remote)
        }
        return try await callDecodable(
            method: RpcConstants.Method.gitCreatePr,
            params: .object(obj),
            as: PrCreateResult.self
        )
    }

    /// 查询当前分支关联 GitHub PR 的 CI 检查状态
    public func prChecks(worktreeId: String) async throws -> PrChecksResult {
        try await callDecodable(
            method: RpcConstants.Method.gitPrChecks,
            params: .object(["worktree_id": .string(worktreeId)]),
            as: PrChecksResult.self
        )
    }

    /// 拉取或传入 CI 失败日志并回灌给当前 Worktree 活跃 Agent 修复
    public func feedCiToAgent(
        worktreeId: String,
        customFailureLog: String? = nil,
        failedCheckNames: [String]? = nil
    ) async throws -> FeedCiResult {
        var obj: [String: JSONValue] = [
            "worktree_id": .string(worktreeId),
        ]
        if let customFailureLog, !customFailureLog.isEmpty {
            obj["custom_failure_log"] = .string(customFailureLog)
        }
        if let failedCheckNames, !failedCheckNames.isEmpty {
            obj["failed_check_names"] = .array(failedCheckNames.map { .string($0) })
        }
        return try await callDecodable(
            method: RpcConstants.Method.gitFeedCiToAgent,
            params: .object(obj),
            as: FeedCiResult.self
        )
    }

    public func spawnSession(
        worktreeId: String,
        agentKind: AgentKind,
        prompt: String? = nil,
        presetId: String? = nil,
        command: [String]? = nil
    ) async throws -> Session {
        var obj: [String: JSONValue] = [
            "worktree_id": .string(worktreeId),
            "agent_kind": .string(agentKind.rawValue),
        ]
        if let prompt, !prompt.isEmpty {
            obj["prompt"] = .string(prompt)
        }
        if let presetId, !presetId.isEmpty {
            obj["preset_id"] = .string(presetId)
        }
        if let command, !command.isEmpty {
            obj["command"] = .array(command.map { .string($0) })
        }
        let value = try await call(method: RpcConstants.Method.sessionSpawn, params: .object(obj))
        if let sess = value.objectValue?["session"] {
            return try sess.decode(Session.self)
        }
        return try value.decode(Session.self)
    }

    /// 将指令加入会话 Steering Queue（`dispatchIfIdle` 为 true 且会话空闲时立即派发）
    public func queuePrompt(
        sessionId: String,
        promptText: String,
        dispatchIfIdle: Bool = true
    ) async throws -> EnqueuePromptResult {
        try await callDecodable(
            method: RpcConstants.Method.sessionQueuePrompt,
            params: .object([
                "session_id": .string(sessionId),
                "prompt_text": .string(promptText),
                "dispatch_if_idle": .bool(dispatchIfIdle),
            ]),
            as: EnqueuePromptResult.self
        )
    }

    /// 获取会话当前的 Steering Queue 排队指令列表
    public func listQueue(sessionId: String, includeHistory: Bool = false) async throws -> [QueuedPromptItem] {
        let value = try await call(
            method: RpcConstants.Method.sessionListQueue,
            params: .object([
                "session_id": .string(sessionId),
                "include_history": .bool(includeHistory),
            ])
        )
        if let items = value.objectValue?["items"] {
            return try items.decode([QueuedPromptItem].self)
        }
        return try value.decode([QueuedPromptItem].self)
    }

    /// 从队列中移除指定待发送指令
    public func removeQueuedPrompt(id: String) async throws -> Bool {
        let value = try await call(
            method: RpcConstants.Method.sessionRemoveQueuedPrompt,
            params: .object(["id": .string(id)])
        )
        return value.objectValue?["removed"]?.boolValue ?? false
    }

    /// 将指定排队指令置顶为第一顺位
    public func promoteQueuedPrompt(id: String) async throws -> QueuedPromptItem {
        let value = try await call(
            method: RpcConstants.Method.sessionPromoteQueuedPrompt,
            params: .object(["id": .string(id)])
        )
        if let item = value.objectValue?["item"] {
            return try item.decode(QueuedPromptItem.self)
        }
        return try value.decode(QueuedPromptItem.self)
    }

    /// 清空指定会话全部待发送排队指令，返回清理条数
    public func clearQueue(sessionId: String) async throws -> Int {
        let value = try await call(
            method: RpcConstants.Method.sessionClearQueue,
            params: .object(["session_id": .string(sessionId)])
        )
        return Int(value.objectValue?["cleared_count"]?.int64Value ?? 0)
    }

    /// 挂载终端流，解析 `session`、`stream_id`、`replay_bytes` 及可选 `replay_base64`
    public func attachSession(sessionId: String) async throws -> AttachSessionResult {
        try await callDecodable(
            method: RpcConstants.Method.sessionAttach,
            params: .object(["session_id": .string(sessionId)]),
            as: AttachSessionResult.self
        )
    }

    public func detachSession(sessionId: String) async throws {
        _ = try await call(
            method: RpcConstants.Method.sessionDetach,
            params: .object(["session_id": .string(sessionId)])
        )
    }

    /// 安全软休眠会话，返回是否被活跃监听端口阻断及恢复令牌信息
    public func suspendSession(sessionId: String, force: Bool = false) async throws -> SuspendSessionResult {
        try await callDecodable(
            method: RpcConstants.Method.sessionSuspend,
            params: .object([
                "session_id": .string(sessionId),
                "force": .bool(force),
            ]),
            as: SuspendSessionResult.self
        )
    }

    public func resumeSession(sessionId: String) async throws {
        _ = try await call(
            method: RpcConstants.Method.sessionResume,
            params: .object(["session_id": .string(sessionId)])
        )
    }

    public func respondPermission(requestId: String, decision: PermissionDecision) async throws {
        _ = try await call(
            method: RpcConstants.Method.permissionRespond,
            params: .object([
                "request_id": .string(requestId),
                "decision": .string(decision.rawValue),
            ])
        )
    }

    public func memorySummary() async throws -> GlobalMemorySummary {
        try await callDecodable(method: RpcConstants.Method.memorySummary, as: GlobalMemorySummary.self)
    }

    /// 获取全局与各会话实时 Token 用量及 USD 成本汇总（`cost.summary`）
    public func costSummary() async throws -> CostSummary {
        try await callDecodable(method: RpcConstants.Method.costSummary, as: CostSummary.self)
    }

    // MARK: - 零污染轮次快照（Checkpoint / Time-Travel）

    /// 为指定 Worktree 创建零污染轮次快照
    public func createCheckpoint(worktreeId: String, label: String? = nil) async throws -> WorktreeCheckpoint {
        var obj: [String: JSONValue] = [
            "worktree_id": .string(worktreeId),
        ]
        if let label = label?.trimmingCharacters(in: .whitespacesAndNewlines), !label.isEmpty {
            obj["label"] = .string(label)
        }
        let value = try await call(method: RpcConstants.Method.checkpointCreate, params: .object(obj))
        if let cp = value.objectValue?["checkpoint"] {
            return try cp.decode(WorktreeCheckpoint.self)
        }
        return try value.decode(WorktreeCheckpoint.self)
    }

    /// 列出指定 Worktree 的全部轮次快照（按轮次倒序）
    public func listCheckpoints(worktreeId: String) async throws -> [WorktreeCheckpoint] {
        let value = try await call(
            method: RpcConstants.Method.checkpointList,
            params: .object(["worktree_id": .string(worktreeId)])
        )
        if let items = value.objectValue?["checkpoints"] {
            return try items.decode([WorktreeCheckpoint].self)
        }
        return try value.decode([WorktreeCheckpoint].self)
    }

    /// 查看指定快照 Diff（`compareToWorkingTree == true` 时对比当前工作区实时状态）
    public func diffCheckpoint(
        checkpointId: String,
        compareToWorkingTree: Bool = false
    ) async throws -> GitDiffResponse {
        try await callDecodable(
            method: RpcConstants.Method.checkpointDiff,
            params: .object([
                "checkpoint_id": .string(checkpointId),
                "compare_to_working_tree": .bool(compareToWorkingTree),
            ]),
            as: GitDiffResponse.self
        )
    }

    /// 安全时光倒流回滚到指定快照（自动先生成回滚前安全备份快照）
    public func restoreCheckpoint(checkpointId: String) async throws -> CheckpointRestoreResult {
        try await callDecodable(
            method: RpcConstants.Method.checkpointRestore,
            params: .object(["checkpoint_id": .string(checkpointId)]),
            as: CheckpointRestoreResult.self
        )
    }

    /// 删除指定快照记录及其隐藏 Git 引用
    public func deleteCheckpoint(checkpointId: String) async throws -> Bool {
        let value = try await call(
            method: RpcConstants.Method.checkpointDelete,
            params: .object(["checkpoint_id": .string(checkpointId)])
        )
        return value.objectValue?["deleted"]?.boolValue ?? false
    }

    // MARK: - Chrome Design Mode 扩展网关按需控制

    /// 查询 Chrome Design Mode 本地网关当前状态（`extension.status`）
    public func extensionStatus() async throws -> ExtensionGatewayStatus {
        try await callDecodable(
            method: RpcConstants.Method.extensionStatus,
            as: ExtensionGatewayStatus.self
        )
    }

    /// 按需开启或关闭 Chrome Design Mode 本地认证网关（`extension.toggle`）
    public func toggleExtensionGateway(enabled: Bool) async throws -> ExtensionGatewayToggleResult {
        try await callDecodable(
            method: RpcConstants.Method.extensionToggle,
            params: .object(["enabled": .bool(enabled)]),
            as: ExtensionGatewayToggleResult.self
        )
    }

    // MARK: - Personal Bot 与 KeelDive 跨端 UDS 代理

    /// 向 Personal Bot 总控大脑发起单轮对话（可联动 Coding Workers 与 KeelDive 桌面执行臂）
    public func botChat(message: String, source: String = "floating_bar") async throws -> BotChatResult {
        try await callDecodable(
            method: RpcConstants.Method.botChat,
            params: .object([
                "message": .string(message),
                "source": .string(source),
            ]),
            as: BotChatResult.self,
            timeoutSeconds: 60.0
        )
    }

    /// 将当前 macOS Keel.app 客户端注册为 KeelDive 桌面执行端并上报权限/状态快照
    @discardableResult
    public func diveRegisterExecutor(
        accessibilityGranted: Bool,
        screenRecordingGranted: Bool,
        dryRunDefault: Bool,
        isAborted: Bool,
        privacyBlacklistCount: Int,
        recentActionsCount: UInt64 = 0
    ) async throws -> DiveExecutorStatus {
        try await callDecodable(
            method: RpcConstants.Method.diveRegisterExecutor,
            params: .object([
                "accessibility_granted": .bool(accessibilityGranted),
                "screen_recording_granted": .bool(screenRecordingGranted),
                "dry_run_default": .bool(dryRunDefault),
                "is_aborted": .bool(isAborted),
                "privacy_blacklist_count": .integer(Int64(privacyBlacklistCount)),
                "recent_actions_count": .integer(Int64(recentActionsCount)),
            ]),
            as: DiveExecutorStatus.self
        )
    }

    /// 向 Daemon 回传 `event.dive_command` 的本地执行或观测结果
    @discardableResult
    public func diveReportResult(
        requestId: String,
        ok: Bool,
        result: JSONValue? = nil,
        error: String? = nil
    ) async throws -> Bool {
        var obj: [String: JSONValue] = [
            "request_id": .string(requestId),
            "ok": .bool(ok),
        ]
        if let result {
            obj["result"] = result
        }
        if let error, !error.isEmpty {
            obj["error"] = .string(error)
        }
        let val = try await call(
            method: RpcConstants.Method.diveReportResult,
            params: .object(obj)
        )
        return val.objectValue?["accepted"]?.boolValue ?? false
    }

    /// 查询当前在线的 KeelDive 执行端状态（`dive.status`）
    public func diveStatus() async throws -> DiveExecutorStatus {
        try await callDecodable(
            method: RpcConstants.Method.diveStatus,
            as: DiveExecutorStatus.self
        )
    }

    /// 通过 UDS 代理触发远程/本地 KeelDive 紧急刹停（`dive.abort`）
    @discardableResult
    public func diveAbort(reason: String? = nil) async throws -> JSONValue {
        var obj: [String: JSONValue] = [:]
        if let reason = reason?.trimmingCharacters(in: .whitespacesAndNewlines), !reason.isEmpty {
            obj["reason"] = .string(reason)
        }
        return try await call(
            method: RpcConstants.Method.diveAbort,
            params: obj.isEmpty ? nil : .object(obj)
        )
    }

    /// 查询持久化的 KeelDive 桌面动作审计日志（`dive.audit_log`）
    public func diveAuditLog(limit: Int = 20) async throws -> [DiveAuditRecord] {
        let val = try await call(
            method: RpcConstants.Method.diveAuditLog,
            params: .object(["limit": .integer(Int64(max(1, limit)))])
        )
        if let records = val.objectValue?["records"] {
            return try records.decode([DiveAuditRecord].self)
        }
        return try val.decode([DiveAuditRecord].self)
    }

    // MARK: - 内部 Socket I/O（仅在 ioQueue 上调用）

    private func openSocketAndStartSources() throws {
        teardownConnection(error: UdsClientError.disconnectedDuringCall)
        updateState(.connecting)

        let rawFd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard rawFd >= 0 else {
            throw UdsClientError.systemCallFailed(
                operation: "socket",
                errnoValue: errno,
                message: String(cString: strerror(errno))
            )
        }

        // 防止对端关闭后触发 SIGPIPE 导致进程意外退出
        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(
            rawFd,
            SOL_SOCKET,
            SO_NOSIGPIPE,
            &noSigPipe,
            socklen_t(MemoryLayout<Int32>.size)
        )

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let maxSunPathLen = MemoryLayout.size(ofValue: addr.sun_path)
        let pathBytes = Array(socketPath.utf8)
        guard pathBytes.count < maxSunPathLen else {
            Darwin.close(rawFd)
            throw UdsClientError.socketPathTooLong(socketPath)
        }

        withUnsafeMutablePointer(to: &addr.sun_path) { sunPathPtr in
            let charPtr = UnsafeMutableRawPointer(sunPathPtr).assumingMemoryBound(to: CChar.self)
            for (index, byte) in pathBytes.enumerated() {
                charPtr[index] = CChar(bitPattern: byte)
            }
            charPtr[pathBytes.count] = 0
        }

        let connectResult = withUnsafePointer(to: &addr) { addrPtr in
            addrPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.connect(rawFd, sockPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connectResult == 0 else {
            let err = errno
            Darwin.close(rawFd)
            throw UdsClientError.systemCallFailed(
                operation: "connect(\(socketPath))",
                errnoValue: err,
                message: String(cString: strerror(err))
            )
        }

        // 切换为非阻塞 I/O 模式供 DispatchSource 调度
        let flags = Darwin.fcntl(rawFd, F_GETFL, 0)
        if flags >= 0 {
            _ = Darwin.fcntl(rawFd, F_SETFL, flags | O_NONBLOCK)
        }

        self.fd = rawFd
        self.decoder.reset()
        self.outboundBuffer.removeAll(keepingCapacity: false)
        self.outboundOffset = 0
        self.reconnectAttempt = 0

        let rSource = DispatchSource.makeReadSource(fileDescriptor: rawFd, queue: ioQueue)
        rSource.setEventHandler { [weak self] in
            self?.handleReadable()
        }
        rSource.setCancelHandler { [rawFd] in
            Darwin.close(rawFd)
        }
        self.readSource = rSource

        let wSource = DispatchSource.makeWriteSource(fileDescriptor: rawFd, queue: ioQueue)
        wSource.setEventHandler { [weak self] in
            self?.flushOutbound()
        }
        self.writeSource = wSource
        self.isWriteSourceResumed = false

        let timer = DispatchSource.makeTimerSource(queue: ioQueue)
        timer.schedule(deadline: .now() + .seconds(10), repeating: .seconds(10))
        timer.setEventHandler { [weak self] in
            guard let self, self.fd >= 0 else { return }
            let ts = UInt64(max(0, Date().timeIntervalSince1970 * 1000.0))
            try? self.enqueueFrameOnIoQueue(Frame.heartbeat(timestampMs: ts))
        }
        self.heartbeatTimer = timer

        rSource.resume()
        timer.resume()

        updateState(.connected(socketPath: socketPath))
    }

    private func enqueueFrameOnIoQueue(_ frame: Frame) throws {
        guard fd >= 0 else {
            throw UdsClientError.notConnected
        }
        let encoded: Data
        do {
            encoded = try FrameCodec.encode(frame)
        } catch let frameErr as FrameError {
            throw UdsClientError.frameError(frameErr)
        }
        if outboundOffset >= outboundBuffer.count {
            outboundBuffer.removeAll(keepingCapacity: true)
            outboundOffset = 0
        }
        outboundBuffer.append(encoded)
        flushOutbound()
    }

    private func flushOutbound() {
        guard fd >= 0 else { return }

        while outboundOffset < outboundBuffer.count {
            let remaining = outboundBuffer.count - outboundOffset
            let written: Int = outboundBuffer.withUnsafeBytes { rawPtr in
                guard let base = rawPtr.baseAddress else { return 0 }
                let ptr = base.advanced(by: outboundOffset)
                return Darwin.write(fd, ptr, remaining)
            }

            if written > 0 {
                outboundOffset += written
            } else if written < 0 {
                let err = errno
                if err == EINTR {
                    continue
                }
                if err == EAGAIN || err == EWOULDBLOCK {
                    if let wSource = writeSource, !isWriteSourceResumed {
                        wSource.resume()
                        isWriteSourceResumed = true
                    }
                    return
                }
                handleDisconnect(
                    error: UdsClientError.systemCallFailed(
                        operation: "write",
                        errnoValue: err,
                        message: String(cString: strerror(err))
                    )
                )
                return
            } else {
                break
            }
        }

        // 所有挂起字节已全部写出，清空缓冲并暂停写事件源
        outboundBuffer.removeAll(keepingCapacity: true)
        outboundOffset = 0
        if let wSource = writeSource, isWriteSourceResumed {
            wSource.suspend()
            isWriteSourceResumed = false
        }
    }

    private func handleReadable() {
        guard fd >= 0 else { return }
        var tempBuf = [UInt8](repeating: 0, count: 64 * 1024)

        while true {
            let bytesRead = Darwin.read(fd, &tempBuf, tempBuf.count)
            if bytesRead > 0 {
                decoder.append(Data(bytes: tempBuf, count: bytesRead))
                do {
                    let frames = try decoder.drainFrames()
                    for frame in frames {
                        dispatchIncomingFrame(frame)
                    }
                } catch let frameErr as FrameError {
                    handleDisconnect(error: UdsClientError.frameError(frameErr))
                    return
                } catch {
                    handleDisconnect(error: error)
                    return
                }
            } else if bytesRead == 0 {
                // 对端优雅关闭连接
                handleDisconnect(error: UdsClientError.disconnectedDuringCall)
                return
            } else {
                let err = errno
                if err == EINTR {
                    continue
                }
                if err == EAGAIN || err == EWOULDBLOCK {
                    return
                }
                handleDisconnect(
                    error: UdsClientError.systemCallFailed(
                        operation: "read",
                        errnoValue: err,
                        message: String(cString: strerror(err))
                    )
                )
                return
            }
        }
    }

    private func dispatchIncomingFrame(_ frame: Frame) {
        switch frame.frameType {
        case .rpcJson:
            do {
                let msg = try IncomingRpcMessage.decode(from: frame.payload)
                switch msg {
                case .response(let resp):
                    if let id = resp.id, let pending = pendingRequests.removeValue(forKey: id) {
                        pending.timeoutWorkItem.cancel()
                        if let rpcErr = resp.error {
                            pending.continuation.resume(throwing: rpcErr)
                        } else {
                            pending.continuation.resume(returning: resp.result ?? .null)
                        }
                    }
                case .notification(let notif):
                    let handler = callbackLock.withLock { _eventHandler }
                    handler?(notif)
                }
            } catch {
                // 忽略单条损坏的 JSON 消息，保持连接不断开
            }

        case .ptyOutput:
            let handler = callbackLock.withLock { _ptyOutputHandler }
            handler?(frame.streamId, frame.payload)

        case .ptyInput, .ptyResize:
            // 客户端通常不会收到输入/尺寸帧，忽略
            break

        case .heartbeat:
            // 心跳帧用于维持连接活性
            break
        }
    }

    private func handleDisconnect(error: Error) {
        teardownConnection(error: error)
        if autoReconnect && !manuallyStopped {
            scheduleReconnect(reason: error.localizedDescription)
        } else {
            updateState(.disconnected)
        }
    }

    private func scheduleReconnect(reason: String) {
        reconnectWorkItem?.cancel()
        reconnectAttempt += 1
        let attempt = reconnectAttempt
        // 指数退避：0.25s -> 0.5s -> 1s -> 2s -> 4s -> 上限 5s
        let delay = min(5.0, 0.25 * pow(2.0, Double(max(0, attempt - 1))))
        updateState(.reconnecting(attempt: attempt, reason: reason))

        let workItem = DispatchWorkItem { [weak self] in
            guard let self, self.autoReconnect, !self.manuallyStopped else { return }
            do {
                try self.openSocketAndStartSources()
            } catch {
                self.scheduleReconnect(reason: error.localizedDescription)
            }
        }
        reconnectWorkItem = workItem
        ioQueue.asyncAfter(deadline: .now() + delay, execute: workItem)
    }

    private func teardownConnection(error: Error) {
        heartbeatTimer?.cancel()
        heartbeatTimer = nil

        if let wSource = writeSource {
            if !isWriteSourceResumed {
                // macOS DispatchSource 规定 cancel 前必须处于非挂起状态
                wSource.resume()
                isWriteSourceResumed = true
            }
            wSource.cancel()
            writeSource = nil
            isWriteSourceResumed = false
        }

        if let rSource = readSource {
            rSource.cancel()
            readSource = nil
        } else if fd >= 0 {
            Darwin.close(fd)
        }

        fd = -1
        decoder.reset()
        outboundBuffer.removeAll(keepingCapacity: false)
        outboundOffset = 0

        let dangling = pendingRequests
        pendingRequests.removeAll()
        for (_, pending) in dangling {
            pending.timeoutWorkItem.cancel()
            pending.continuation.resume(throwing: error)
        }
    }

    private func updateState(_ state: UdsConnectionState) {
        currentState = state
        let handler = callbackLock.withLock { _connectionStateHandler }
        handler?(state)
    }
}
