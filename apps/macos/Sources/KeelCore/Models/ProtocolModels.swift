// Keel 核心协议领域模型与 JSON-RPC 2.0 结构
// 与 crates/keel-protocol/src/models.rs 及 rpc.rs 保持 100% 字节与字段级对齐

import Foundation

// MARK: - 通用 Sendable JSON 值

/// 线程安全的动态 JSON 值枚举（对应 Rust `serde_json::Value`）
public enum JSONValue: Codable, Hashable, Sendable {
    case null
    case bool(Bool)
    case integer(Int64)
    case double(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let boolValue = try? container.decode(Bool.self) {
            self = .bool(boolValue)
        } else if let intValue = try? container.decode(Int64.self) {
            self = .integer(intValue)
        } else if let doubleValue = try? container.decode(Double.self) {
            self = .double(doubleValue)
        } else if let stringValue = try? container.decode(String.self) {
            self = .string(stringValue)
        } else if let arrayValue = try? container.decode([JSONValue].self) {
            self = .array(arrayValue)
        } else if let objectValue = try? container.decode([String: JSONValue].self) {
            self = .object(objectValue)
        } else {
            throw DecodingError.dataCorruptedError(
                in: container,
                debugDescription: "无法解码为有效的 JSONValue"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null:
            try container.encodeNil()
        case .bool(let value):
            try container.encode(value)
        case .integer(let value):
            try container.encode(value)
        case .double(let value):
            try container.encode(value)
        case .string(let value):
            try container.encode(value)
        case .array(let value):
            try container.encode(value)
        case .object(let value):
            try container.encode(value)
        }
    }

    /// 便捷读取字符串值
    public var stringValue: String? {
        if case .string(let s) = self { return s }
        return nil
    }

    /// 便捷读取整数值
    public var int64Value: Int64? {
        if case .integer(let i) = self { return i }
        return nil
    }

    /// 便捷读取布尔值
    public var boolValue: Bool? {
        if case .bool(let b) = self { return b }
        return nil
    }

    /// 便捷读取对象字典
    public var objectValue: [String: JSONValue]? {
        if case .object(let obj) = self { return obj }
        return nil
    }

    /// 便捷读取数组
    public var arrayValue: [JSONValue]? {
        if case .array(let arr) = self { return arr }
        return nil
    }

    /// 将当前 `JSONValue` 转为强类型 `Decodable` 模型
    public func decode<T: Decodable>(_ type: T.Type) throws -> T {
        let data = try JSONEncoder().encode(self)
        return try JSONDecoder().decode(T.self, from: data)
    }

    /// 将任意 `Encodable` 转换为 `JSONValue`
    public static func from<T: Encodable>(_ value: T) throws -> JSONValue {
        let data = try JSONEncoder().encode(value)
        return try JSONDecoder().decode(JSONValue.self, from: data)
    }
}

// MARK: - 领域枚举

/// 支持托管的编程 Agent 类型
public enum AgentKind: String, Codable, Hashable, Sendable, CaseIterable {
    /// Claude Code CLI
    case claude
    /// OpenAI Codex CLI
    case codex
    /// Google Gemini CLI
    case gemini
    /// OpenCode CLI
    case opencode
    /// Aider CLI
    case aider
    /// 遵循 Agent Client Protocol 的通用结构化 Agent
    case acp
    /// 原生交互式 Shell 终端
    case shell
    /// `.keel.toml` 自定义预设 Agent
    case custom

    /// 中文展示名称
    public var displayName: String {
        switch self {
        case .claude: return "Claude Code"
        case .codex: return "Codex"
        case .gemini: return "Gemini CLI"
        case .opencode: return "OpenCode"
        case .aider: return "Aider"
        case .acp: return "ACP Agent"
        case .shell: return "Shell"
        case .custom: return "自定义 Agent"
        }
    }
}

/// Agent 会话底层传输模式
public enum TransportMode: String, Codable, Hashable, Sendable {
    /// 伪终端字节流模式
    case pty
    /// 结构化 JSON-RPC (ACP) 模式
    case acp
}

/// Agent 运行时生命周期状态
public enum AgentState: String, Codable, Hashable, Sendable {
    /// 进程或会话正在初始化
    case starting
    /// 正在执行推理、编辑或工具调用
    case working
    /// 等待用户审批权限请求
    case waitingPermission = "waiting_permission"
    /// 空闲等待下一条指令
    case idle
    /// 任务已完成
    case done
    /// 已通过 SIGSTOP 或持久化挂起以节省内存
    case suspended
    /// 运行出错
    case error

    /// 状态中文标签
    public var displayName: String {
        switch self {
        case .starting: return "启动中"
        case .working: return "运行中"
        case .waitingPermission: return "待审批"
        case .idle: return "空闲"
        case .done: return "已完成"
        case .suspended: return "已休眠"
        case .error: return "异常"
        }
    }
}

/// Worktree 生命周期状态
public enum WorktreeStatus: String, Codable, Hashable, Sendable {
    /// 活跃使用中
    case active
    /// 已归档清理
    case archived
}

/// 进程树节点分类（用于资源画像与 MCP 重复检测）
public enum ProcessCategory: String, Codable, Hashable, Sendable {
    /// 主 Agent 进程
    case agent
    /// MCP 工具服务子进程
    case mcp
    /// 本地开发服务器或构建监听器
    case devServer = "dev_server"
    /// 其他辅助进程
    case other
}

/// Diff 批注所在的代码侧（旧版本 / 新版本）
public enum DiffSide: String, Codable, Hashable, Sendable {
    case old
    case new
}

/// 代码审阅批注流转状态
public enum AnnotationStatus: String, Codable, Hashable, Sendable {
    case open
    case dispatched
    case resolved
    case outdated
}

/// Diff 区块内单行变更类型
public enum GitDiffLineKind: String, Codable, Hashable, Sendable {
    case context
    case add
    case del
}

/// 自动验收门禁执行状态
public enum VerifyStatus: String, Codable, Hashable, Sendable {
    case pending
    case running
    case passed
    case failed
    case skipped
}

/// 多模型赛马对比分组状态
public enum RaceStatus: String, Codable, Hashable, Sendable {
    case running
    case completed
    case cancelled
}

/// 跨 Worktree 同一文件撞车冲突明细
public struct WorktreeFileConflict: Codable, Hashable, Sendable {
    public let filePath: String
    public let worktreeIds: [String]
    public let branches: [String]

    enum CodingKeys: String, CodingKey {
        case filePath = "file_path"
        case worktreeIds = "worktree_ids"
        case branches
    }

    public init(filePath: String, worktreeIds: [String], branches: [String]) {
        self.filePath = filePath
        self.worktreeIds = worktreeIds
        self.branches = branches
    }
}

/// 单个仓库的跨 Worktree 冲突雷达扫描报告
public struct ConflictRadarReport: Codable, Hashable, Sendable {
    public let repoId: String
    public let scannedWorktrees: Int
    public let conflicts: [WorktreeFileConflict]
    public let scannedAt: Int64

    enum CodingKeys: String, CodingKey {
        case repoId = "repo_id"
        case scannedWorktrees = "scanned_worktrees"
        case conflicts
        case scannedAt = "scanned_at"
    }

    public init(
        repoId: String,
        scannedWorktrees: Int,
        conflicts: [WorktreeFileConflict],
        scannedAt: Int64
    ) {
        self.repoId = repoId
        self.scannedWorktrees = scannedWorktrees
        self.conflicts = conflicts
        self.scannedAt = scannedAt
    }
}

/// Worktree 同步基准分支所采用的 Git 合并策略
public enum SyncStrategy: String, Codable, Hashable, Sendable {
    case rebase
    case merge
}

/// `worktree.sync_base` 安全同步操作结果
public struct WorktreeSyncResult: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let baseRef: String
    public let strategy: SyncStrategy
    public let synced: Bool
    public let alreadyUpToDate: Bool
    public let conflictFiles: [String]
    public let newHead: String
    public let message: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case baseRef = "base_ref"
        case strategy
        case synced
        case alreadyUpToDate = "already_up_to_date"
        case conflictFiles = "conflict_files"
        case newHead = "new_head"
        case message
    }

    public init(
        worktreeId: String,
        baseRef: String,
        strategy: SyncStrategy,
        synced: Bool,
        alreadyUpToDate: Bool,
        conflictFiles: [String],
        newHead: String,
        message: String
    ) {
        self.worktreeId = worktreeId
        self.baseRef = baseRef
        self.strategy = strategy
        self.synced = synced
        self.alreadyUpToDate = alreadyUpToDate
        self.conflictFiles = conflictFiles
        self.newHead = newHead
        self.message = message
    }
}

/// 用户对权限请求的审批决策
public enum PermissionDecision: String, Codable, Hashable, Sendable {
    /// 仅本次允许
    case allowOnce = "allow_once"
    /// 本会话/规则永久允许
    case allowAlways = "allow_always"
    /// 拒绝执行
    case deny
}

// MARK: - 核心领域结构体

/// 已注册的 Git 仓库元数据
public struct Repo: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let rootPath: String
    public let defaultBranch: String
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case rootPath = "root_path"
        case defaultBranch = "default_branch"
        case createdAt = "created_at"
    }

    public init(id: String, name: String, rootPath: String, defaultBranch: String, createdAt: Int64) {
        self.id = id
        self.name = name
        self.rootPath = rootPath
        self.defaultBranch = defaultBranch
        self.createdAt = createdAt
    }
}

/// 隔离的 Git Worktree 实例及其端口分配信息
public struct Worktree: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let repoId: String
    public let name: String
    public let branch: String
    public let baseRef: String
    public let worktreePath: String
    public let allocatedPort: UInt16
    public let status: WorktreeStatus
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case repoId = "repo_id"
        case name
        case branch
        case baseRef = "base_ref"
        case worktreePath = "worktree_path"
        case allocatedPort = "allocated_port"
        case status
        case createdAt = "created_at"
    }

    public init(
        id: String,
        repoId: String,
        name: String,
        branch: String,
        baseRef: String,
        worktreePath: String,
        allocatedPort: UInt16,
        status: WorktreeStatus,
        createdAt: Int64
    ) {
        self.id = id
        self.repoId = repoId
        self.name = name
        self.branch = branch
        self.baseRef = baseRef
        self.worktreePath = worktreePath
        self.allocatedPort = allocatedPort
        self.status = status
        self.createdAt = createdAt
    }
}

/// 与 Worktree 绑定的 Agent 会话记录
public struct Session: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let streamId: UInt32
    public let worktreeId: String
    public let agentKind: AgentKind
    public let transportMode: TransportMode
    public let state: AgentState
    public let pgid: Int32?
    public let resumeToken: String?
    public let lastRssBytes: UInt64
    public let peakRssBytes: UInt64
    public let updatedAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case streamId = "stream_id"
        case worktreeId = "worktree_id"
        case agentKind = "agent_kind"
        case transportMode = "transport_mode"
        case state
        case pgid
        case resumeToken = "resume_token"
        case lastRssBytes = "last_rss_bytes"
        case peakRssBytes = "peak_rss_bytes"
        case updatedAt = "updated_at"
    }

    public init(
        id: String,
        streamId: UInt32,
        worktreeId: String,
        agentKind: AgentKind,
        transportMode: TransportMode,
        state: AgentState,
        pgid: Int32? = nil,
        resumeToken: String? = nil,
        lastRssBytes: UInt64 = 0,
        peakRssBytes: UInt64 = 0,
        updatedAt: Int64
    ) {
        self.id = id
        self.streamId = streamId
        self.worktreeId = worktreeId
        self.agentKind = agentKind
        self.transportMode = transportMode
        self.state = state
        self.pgid = pgid
        self.resumeToken = resumeToken
        self.lastRssBytes = lastRssBytes
        self.peakRssBytes = peakRssBytes
        self.updatedAt = updatedAt
    }
}

/// 单个进程树节点采样指标
public struct ProcessTreeNode: Codable, Hashable, Sendable {
    public let pid: UInt32
    public let ppid: UInt32
    public let name: String
    public let command: String
    public let category: ProcessCategory
    public let rssBytes: UInt64
    public let listeningPorts: [UInt16]

    enum CodingKeys: String, CodingKey {
        case pid
        case ppid
        case name
        case command
        case category
        case rssBytes = "rss_bytes"
        case listeningPorts = "listening_ports"
    }

    public init(
        pid: UInt32,
        ppid: UInt32,
        name: String,
        command: String,
        category: ProcessCategory,
        rssBytes: UInt64,
        listeningPorts: [UInt16] = []
    ) {
        self.pid = pid
        self.ppid = ppid
        self.name = name
        self.command = command
        self.category = category
        self.rssBytes = rssBytes
        self.listeningPorts = listeningPorts
    }
}

/// 跨 Worktree 重复拉起的 MCP Server 统计分组
public struct McpDuplicateGroup: Codable, Hashable, Sendable {
    public let serverSignature: String
    public let instanceCount: Int
    public let totalRssBytes: UInt64
    public let wastedRssBytes: UInt64
    public let worktreeIds: [String]

    enum CodingKeys: String, CodingKey {
        case serverSignature = "server_signature"
        case instanceCount = "instance_count"
        case totalRssBytes = "total_rss_bytes"
        case wastedRssBytes = "wasted_rss_bytes"
        case worktreeIds = "worktree_ids"
    }

    public init(
        serverSignature: String,
        instanceCount: Int,
        totalRssBytes: UInt64,
        wastedRssBytes: UInt64,
        worktreeIds: [String]
    ) {
        self.serverSignature = serverSignature
        self.instanceCount = instanceCount
        self.totalRssBytes = totalRssBytes
        self.wastedRssBytes = wastedRssBytes
        self.worktreeIds = worktreeIds
    }
}

/// 单个会话及 Worktree 的进程与内存实时指标
public struct ProcessMetrics: Codable, Hashable, Sendable {
    public let sessionId: String
    public let worktreeId: String
    public let totalRssBytes: UInt64
    public let agentRssBytes: UInt64
    public let mcpRssBytes: UInt64
    public let devServerRssBytes: UInt64
    public let listeningPorts: [UInt16]
    public let processes: [ProcessTreeNode]
    public let sampledAt: Int64

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case totalRssBytes = "total_rss_bytes"
        case agentRssBytes = "agent_rss_bytes"
        case mcpRssBytes = "mcp_rss_bytes"
        case devServerRssBytes = "dev_server_rss_bytes"
        case listeningPorts = "listening_ports"
        case processes
        case sampledAt = "sampled_at"
    }

    public init(
        sessionId: String,
        worktreeId: String,
        totalRssBytes: UInt64,
        agentRssBytes: UInt64,
        mcpRssBytes: UInt64,
        devServerRssBytes: UInt64,
        listeningPorts: [UInt16],
        processes: [ProcessTreeNode],
        sampledAt: Int64
    ) {
        self.sessionId = sessionId
        self.worktreeId = worktreeId
        self.totalRssBytes = totalRssBytes
        self.agentRssBytes = agentRssBytes
        self.mcpRssBytes = mcpRssBytes
        self.devServerRssBytes = devServerRssBytes
        self.listeningPorts = listeningPorts
        self.processes = processes
        self.sampledAt = sampledAt
    }
}

/// 全局内存概览汇总（含重复 MCP 检测）
public struct GlobalMemorySummary: Codable, Hashable, Sendable {
    public let daemonRssBytes: UInt64
    public let totalWorktreesRssBytes: UInt64
    public let duplicateMcpGroups: [McpDuplicateGroup]
    public let sampledAt: Int64

    enum CodingKeys: String, CodingKey {
        case daemonRssBytes = "daemon_rss_bytes"
        case totalWorktreesRssBytes = "total_worktrees_rss_bytes"
        case duplicateMcpGroups = "duplicate_mcp_groups"
        case sampledAt = "sampled_at"
    }

    public init(
        daemonRssBytes: UInt64,
        totalWorktreesRssBytes: UInt64,
        duplicateMcpGroups: [McpDuplicateGroup],
        sampledAt: Int64
    ) {
        self.daemonRssBytes = daemonRssBytes
        self.totalWorktreesRssBytes = totalWorktreesRssBytes
        self.duplicateMcpGroups = duplicateMcpGroups
        self.sampledAt = sampledAt
    }
}

/// 真实 Token 与 USD 费用数据来源
public enum CostSource: String, Codable, Hashable, Sendable {
    /// 从 CLI PTY 终端文本流实时解析
    case outputParser = "output_parser"
    /// 从隔离临时 Hook 事件流采集
    case hook
    /// 从 ACP 结构化 JSON-RPC 通知提取
    case acp
    /// 按内置模型单价表估算
    case estimated

    /// 中文展示名称
    public var displayName: String {
        switch self {
        case .outputParser: return "输出解析"
        case .hook: return "Hook"
        case .acp: return "ACP"
        case .estimated: return "估算"
        }
    }
}

/// 单个会话的实时 Token 用量与 USD 成本账单
public struct SessionCostUsage: Codable, Hashable, Sendable, Identifiable {
    public let sessionId: String
    public let worktreeId: String
    public let agentKind: AgentKind
    public let inputTokens: UInt64
    public let outputTokens: UInt64
    public let cacheReadTokens: UInt64
    public let cacheWriteTokens: UInt64
    public let estimatedCostUsd: Double
    public let modelHint: String?
    public let source: CostSource
    public let updatedAt: Int64

    public var id: String { sessionId }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case agentKind = "agent_kind"
        case inputTokens = "input_tokens"
        case outputTokens = "output_tokens"
        case cacheReadTokens = "cache_read_tokens"
        case cacheWriteTokens = "cache_write_tokens"
        case estimatedCostUsd = "estimated_cost_usd"
        case modelHint = "model_hint"
        case source
        case updatedAt = "updated_at"
    }

    public init(
        sessionId: String,
        worktreeId: String,
        agentKind: AgentKind,
        inputTokens: UInt64,
        outputTokens: UInt64,
        cacheReadTokens: UInt64,
        cacheWriteTokens: UInt64,
        estimatedCostUsd: Double,
        modelHint: String? = nil,
        source: CostSource,
        updatedAt: Int64
    ) {
        self.sessionId = sessionId
        self.worktreeId = worktreeId
        self.agentKind = agentKind
        self.inputTokens = inputTokens
        self.outputTokens = outputTokens
        self.cacheReadTokens = cacheReadTokens
        self.cacheWriteTokens = cacheWriteTokens
        self.estimatedCostUsd = estimatedCostUsd
        self.modelHint = modelHint
        self.source = source
        self.updatedAt = updatedAt
    }
}

/// 全局 Token 用量与 USD 成本汇总账单
public struct CostSummary: Codable, Hashable, Sendable {
    public let totalCostUsd: Double
    public let totalInputTokens: UInt64
    public let totalOutputTokens: UInt64
    public let totalCacheReadTokens: UInt64
    public let sessions: [SessionCostUsage]
    public let sampledAt: Int64

    enum CodingKeys: String, CodingKey {
        case totalCostUsd = "total_cost_usd"
        case totalInputTokens = "total_input_tokens"
        case totalOutputTokens = "total_output_tokens"
        case totalCacheReadTokens = "total_cache_read_tokens"
        case sessions
        case sampledAt = "sampled_at"
    }

    public init(
        totalCostUsd: Double,
        totalInputTokens: UInt64,
        totalOutputTokens: UInt64,
        totalCacheReadTokens: UInt64,
        sessions: [SessionCostUsage],
        sampledAt: Int64
    ) {
        self.totalCostUsd = totalCostUsd
        self.totalInputTokens = totalInputTokens
        self.totalOutputTokens = totalOutputTokens
        self.totalCacheReadTokens = totalCacheReadTokens
        self.sessions = sessions
        self.sampledAt = sampledAt
    }
}

/// Worktree 与关联会话、实时资源指标聚合视图（用于侧边栏与看板渲染）
public struct WorktreeBundle: Codable, Hashable, Sendable, Identifiable {
    public let worktree: Worktree
    public let session: Session?
    public let sessions: [Session]?
    public let metrics: ProcessMetrics?
    public let cost: SessionCostUsage?
    public let dirtyFilesCount: Int?
    public let openAnnotationsCount: Int?
    public let queuedPromptsCount: Int?

    public var id: String { worktree.id }

    /// 提取当前活跃或主会话
    public var primarySession: Session? {
        session ?? sessions?.first
    }

    enum CodingKeys: String, CodingKey {
        case worktree
        case session
        case sessions
        case metrics
        case cost
        case dirtyFilesCount = "dirty_files_count"
        case openAnnotationsCount = "open_annotations_count"
        case queuedPromptsCount = "queued_prompts_count"
    }

    public init(
        worktree: Worktree,
        session: Session? = nil,
        sessions: [Session]? = nil,
        metrics: ProcessMetrics? = nil,
        cost: SessionCostUsage? = nil,
        dirtyFilesCount: Int? = nil,
        openAnnotationsCount: Int? = nil,
        queuedPromptsCount: Int? = nil
    ) {
        self.worktree = worktree
        self.session = session
        self.sessions = sessions
        self.metrics = metrics
        self.cost = cost
        self.dirtyFilesCount = dirtyFilesCount
        self.openAnnotationsCount = openAnnotationsCount
        self.queuedPromptsCount = queuedPromptsCount
    }
}

/// 本机已探测到的生态 CLI Agent 与 `.keel.toml` 自定义预设信息
public struct AvailableAgentInfo: Codable, Hashable, Sendable, Identifiable {
    public let kind: AgentKind
    public let id: String
    public let displayName: String
    public let binary: String
    public let installed: Bool
    public let resolvedPath: String?
    public let isCustom: Bool

    enum CodingKeys: String, CodingKey {
        case kind
        case id
        case displayName = "display_name"
        case binary
        case installed
        case resolvedPath = "resolved_path"
        case isCustom = "is_custom"
    }

    public init(
        kind: AgentKind,
        id: String,
        displayName: String,
        binary: String,
        installed: Bool,
        resolvedPath: String? = nil,
        isCustom: Bool = false
    ) {
        self.kind = kind
        self.id = id
        self.displayName = displayName
        self.binary = binary
        self.installed = installed
        self.resolvedPath = resolvedPath
        self.isCustom = isCustom
    }
}

/// Steering Queue 排队指令状态
public enum QueuedPromptStatus: String, Codable, Hashable, Sendable {
    case pending
    case dispatched
    case cancelled
}

/// Steering Queue 单条排队指令条目
public struct QueuedPromptItem: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let sessionId: String
    public let worktreeId: String
    public let promptText: String
    public let position: Int64
    public let status: QueuedPromptStatus
    public let createdAt: Int64
    public let dispatchedAt: Int64?

    enum CodingKeys: String, CodingKey {
        case id
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case promptText = "prompt_text"
        case position
        case status
        case createdAt = "created_at"
        case dispatchedAt = "dispatched_at"
    }

    public init(
        id: String,
        sessionId: String,
        worktreeId: String,
        promptText: String,
        position: Int64,
        status: QueuedPromptStatus,
        createdAt: Int64,
        dispatchedAt: Int64? = nil
    ) {
        self.id = id
        self.sessionId = sessionId
        self.worktreeId = worktreeId
        self.promptText = promptText
        self.position = position
        self.status = status
        self.createdAt = createdAt
        self.dispatchedAt = dispatchedAt
    }
}

/// `session.queue_prompt` 入队响应结果
public struct EnqueuePromptResult: Codable, Hashable, Sendable {
    public let item: QueuedPromptItem
    public let dispatchedImmediately: Bool
    public let pendingCount: Int

    enum CodingKeys: String, CodingKey {
        case item
        case dispatchedImmediately = "dispatched_immediately"
        case pendingCount = "pending_count"
    }

    public init(item: QueuedPromptItem, dispatchedImmediately: Bool, pendingCount: Int) {
        self.item = item
        self.dispatchedImmediately = dispatchedImmediately
        self.pendingCount = pendingCount
    }
}

/// 队列状态更新推送事件载荷（`event.queue_updated`）
public struct QueueUpdatedEvent: Codable, Hashable, Sendable {
    public let sessionId: String
    public let worktreeId: String
    public let pendingCount: Int

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case pendingCount = "pending_count"
    }
}

/// 安全软休眠 RPC 响应结果（`session.suspend`）
public struct SuspendSessionResult: Codable, Hashable, Sendable {
    public let suspended: Bool
    public let blockedReason: String?
    public let activePorts: [UInt16]
    public let resumeToken: String?

    enum CodingKeys: String, CodingKey {
        case suspended
        case blockedReason = "blocked_reason"
        case activePorts = "active_ports"
        case resumeToken = "resume_token"
    }

    public init(
        suspended: Bool,
        blockedReason: String? = nil,
        activePorts: [UInt16] = [],
        resumeToken: String? = nil
    ) {
        self.suspended = suspended
        self.blockedReason = blockedReason
        self.activePorts = activePorts
        self.resumeToken = resumeToken
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.suspended = try container.decode(Bool.self, forKey: .suspended)
        self.blockedReason = try container.decodeIfPresent(String.self, forKey: .blockedReason)
        self.activePorts = try container.decodeIfPresent([UInt16].self, forKey: .activePorts) ?? []
        self.resumeToken = try container.decodeIfPresent(String.self, forKey: .resumeToken)
    }
}

/// 挂载会话流响应结果（`session.attach`）
public struct AttachSessionResult: Codable, Hashable, Sendable {
    public let session: Session?
    public let streamId: UInt32
    public let replayBytes: Int
    /// 可选的内嵌 Base64 历史回放字节（兼容扩展传输格式）
    public let replayBase64: String?

    enum CodingKeys: String, CodingKey {
        case session
        case streamId = "stream_id"
        case replayBytes = "replay_bytes"
        case replayBase64 = "replay_base64"
        case dataBase64 = "data_base64"
    }

    public init(
        session: Session? = nil,
        streamId: UInt32,
        replayBytes: Int = 0,
        replayBase64: String? = nil
    ) {
        self.session = session
        self.streamId = streamId
        self.replayBytes = replayBytes
        self.replayBase64 = replayBase64
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.session = try container.decodeIfPresent(Session.self, forKey: .session)
        self.streamId = try container.decode(UInt32.self, forKey: .streamId)
        self.replayBytes = try container.decodeIfPresent(Int.self, forKey: .replayBytes) ?? 0
        self.replayBase64 = try container.decodeIfPresent(String.self, forKey: .replayBase64)
            ?? (try container.decodeIfPresent(String.self, forKey: .dataBase64))
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(session, forKey: .session)
        try container.encode(streamId, forKey: .streamId)
        try container.encode(replayBytes, forKey: .replayBytes)
        try container.encodeIfPresent(replayBase64, forKey: .replayBase64)
    }

    /// 将内嵌 Base64 回放快照解码为原始字节
    public var decodedReplayData: Data? {
        guard let replayBase64, let data = Data(base64Encoded: replayBase64) else {
            return nil
        }
        return data
    }
}

/// Daemon 元信息响应（`daemon.info`）
public struct DaemonInfo: Codable, Hashable, Sendable {
    public let version: String
    public let pid: UInt32
    public let socketPath: String
    public let listeningPortsCount: Int?
    public let listeningTcpPorts: JSONValue?
    public let rssBytes: UInt64?
    public let daemonRssBytes: UInt64?
    public let uptimeMs: UInt64?
    public let uptimeSec: UInt64?
    public let os: String?
    public let arch: String?

    enum CodingKeys: String, CodingKey {
        case version
        case pid
        case socketPath = "socket_path"
        case listeningPortsCount = "listening_ports_count"
        case listeningTcpPorts = "listening_tcp_ports"
        case rssBytes = "rss_bytes"
        case daemonRssBytes = "daemon_rss_bytes"
        case uptimeMs = "uptime_ms"
        case uptimeSec = "uptime_sec"
        case os
        case arch
    }

    public init(
        version: String,
        pid: UInt32,
        socketPath: String,
        listeningPortsCount: Int? = 0,
        listeningTcpPorts: JSONValue? = nil,
        rssBytes: UInt64? = nil,
        daemonRssBytes: UInt64? = nil,
        uptimeMs: UInt64? = nil,
        uptimeSec: UInt64? = nil,
        os: String? = nil,
        arch: String? = nil
    ) {
        self.version = version
        self.pid = pid
        self.socketPath = socketPath
        self.listeningPortsCount = listeningPortsCount
        self.listeningTcpPorts = listeningTcpPorts
        self.rssBytes = rssBytes
        self.daemonRssBytes = daemonRssBytes
        self.uptimeMs = uptimeMs
        self.uptimeSec = uptimeSec
        self.os = os
        self.arch = arch
    }
}

/// 绑定在具体文件行号上的代码审阅批注
public struct ReviewAnnotation: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let worktreeId: String
    public let commitHash: String
    public let filePath: String
    public let side: DiffSide
    public let lineStart: UInt32
    public let lineEnd: UInt32
    public let codeSnippet: String
    public let commentBody: String
    public let status: AnnotationStatus
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case worktreeId = "worktree_id"
        case commitHash = "commit_hash"
        case filePath = "file_path"
        case side
        case lineStart = "line_start"
        case lineEnd = "line_end"
        case codeSnippet = "code_snippet"
        case commentBody = "comment_body"
        case status
        case createdAt = "created_at"
    }
}

/// 单个文件的 Git 状态摘要
public struct GitFileStatus: Codable, Hashable, Sendable {
    public let path: String
    public let statusCode: String
    public let staged: Bool
    public let additions: UInt32
    public let deletions: UInt32

    enum CodingKeys: String, CodingKey {
        case path
        case statusCode = "status_code"
        case staged
        case additions
        case deletions
    }
}

/// Diff 区块中的单行内容
public struct GitDiffLine: Codable, Hashable, Sendable {
    public let kind: GitDiffLineKind
    public let oldLine: UInt32?
    public let newLine: UInt32?
    public let content: String

    enum CodingKeys: String, CodingKey {
        case kind
        case oldLine = "old_line"
        case newLine = "new_line"
        case content
    }
}

/// Diff 中的单个 Hunk 区块
public struct GitDiffHunk: Codable, Hashable, Sendable {
    public let header: String
    public let oldStart: UInt32
    public let oldLines: UInt32
    public let newStart: UInt32
    public let newLines: UInt32
    public let lines: [GitDiffLine]

    enum CodingKeys: String, CodingKey {
        case header
        case oldStart = "old_start"
        case oldLines = "old_lines"
        case newStart = "new_start"
        case newLines = "new_lines"
        case lines
    }
}

/// 单个文件的完整 Diff 结构
public struct GitDiffFile: Codable, Hashable, Sendable {
    public let path: String
    public let oldPath: String?
    public let status: String
    public let additions: UInt32
    public let deletions: UInt32
    public let isBinary: Bool
    public let hunks: [GitDiffHunk]

    enum CodingKeys: String, CodingKey {
        case path
        case oldPath = "old_path"
        case status
        case additions
        case deletions
        case isBinary = "is_binary"
        case hunks
    }
}

/// `git.diff` RPC 方法返回体
public struct GitDiffResponse: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let commitHash: String
    public let files: [GitDiffFile]

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case commitHash = "commit_hash"
        case files
    }
}

/// `git.create_pr` 创建 GitHub Pull Request 返回结果
public struct PrCreateResult: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let branch: String
    public let baseRef: String
    public let prUrl: String
    public let draft: Bool
    public let title: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case branch
        case baseRef = "base_ref"
        case prUrl = "pr_url"
        case draft
        case title
    }

    public init(
        worktreeId: String,
        branch: String,
        baseRef: String,
        prUrl: String,
        draft: Bool,
        title: String
    ) {
        self.worktreeId = worktreeId
        self.branch = branch
        self.baseRef = baseRef
        self.prUrl = prUrl
        self.draft = draft
        self.title = title
    }
}

/// 单个 GitHub PR CI 检查项状态
public struct CiCheckItem: Codable, Hashable, Sendable {
    public let name: String
    public let state: String
    public let bucket: String
    public let workflow: String?
    public let link: String?

    public init(
        name: String,
        state: String,
        bucket: String,
        workflow: String? = nil,
        link: String? = nil
    ) {
        self.name = name
        self.state = state
        self.bucket = bucket
        self.workflow = workflow
        self.link = link
    }
}

/// `git.pr_checks` 查询 GitHub PR CI 检查结果
public struct PrChecksResult: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let branch: String
    public let prUrl: String?
    public let checks: [CiCheckItem]
    public let failedCount: Int
    public let passedCount: Int
    public let pendingCount: Int
    public let summary: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case branch
        case prUrl = "pr_url"
        case checks
        case failedCount = "failed_count"
        case passedCount = "passed_count"
        case pendingCount = "pending_count"
        case summary
    }

    public init(
        worktreeId: String,
        branch: String,
        prUrl: String? = nil,
        checks: [CiCheckItem],
        failedCount: Int,
        passedCount: Int,
        pendingCount: Int,
        summary: String
    ) {
        self.worktreeId = worktreeId
        self.branch = branch
        self.prUrl = prUrl
        self.checks = checks
        self.failedCount = failedCount
        self.passedCount = passedCount
        self.pendingCount = pendingCount
        self.summary = summary
    }
}

/// `git.feed_ci_to_agent` 回灌 CI 失败日志给 Agent 修复的结果
public struct FeedCiResult: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let sessionId: String
    public let failedChecks: [String]
    public let promptSent: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case sessionId = "session_id"
        case failedChecks = "failed_checks"
        case promptSent = "prompt_sent"
    }

    public init(
        worktreeId: String,
        sessionId: String,
        failedChecks: [String],
        promptSent: String
    ) {
        self.worktreeId = worktreeId
        self.sessionId = sessionId
        self.failedChecks = failedChecks
        self.promptSent = promptSent
    }
}

/// 轮次快照触发来源
public enum CheckpointTrigger: String, Codable, Hashable, Sendable {
    /// 手动创建
    case manual
    /// 派发红笔批注前自动创建
    case beforeDispatch = "before_dispatch"
    /// Steering Queue 自动派发前自动创建
    case beforeQueueDispatch = "before_queue_dispatch"
    /// Agent 轮次完成后创建
    case agentDone = "agent_done"
    /// 同步基准分支前自动创建
    case beforeSync = "before_sync"
    /// 时光倒流回滚前自动备份
    case beforeRestore = "before_restore"

    /// 中文展示名称
    public var displayName: String {
        switch self {
        case .manual: return "手动"
        case .beforeDispatch: return "派发批注前"
        case .beforeQueueDispatch: return "排队派发前"
        case .agentDone: return "Agent 完成后"
        case .beforeSync: return "同步基准前"
        case .beforeRestore: return "回滚前备份"
        }
    }
}

/// Worktree 零污染轮次快照记录
public struct WorktreeCheckpoint: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let worktreeId: String
    public let seq: UInt32
    public let label: String
    public let trigger: CheckpointTrigger
    public let headCommit: String
    public let snapshotOid: String
    public let snapshotRef: String
    public let filesChanged: UInt32
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case worktreeId = "worktree_id"
        case seq
        case label
        case trigger
        case headCommit = "head_commit"
        case snapshotOid = "snapshot_oid"
        case snapshotRef = "snapshot_ref"
        case filesChanged = "files_changed"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        worktreeId: String,
        seq: UInt32,
        label: String,
        trigger: CheckpointTrigger,
        headCommit: String,
        snapshotOid: String,
        snapshotRef: String,
        filesChanged: UInt32,
        createdAt: Int64
    ) {
        self.id = id
        self.worktreeId = worktreeId
        self.seq = seq
        self.label = label
        self.trigger = trigger
        self.headCommit = headCommit
        self.snapshotOid = snapshotOid
        self.snapshotRef = snapshotRef
        self.filesChanged = filesChanged
        self.createdAt = createdAt
    }
}

/// `checkpoint.restore` 时光倒流回滚结果
public struct CheckpointRestoreResult: Codable, Hashable, Sendable {
    public let restoredCheckpoint: WorktreeCheckpoint
    public let backupCheckpoint: WorktreeCheckpoint?
    public let restoredFiles: Int
    public let removedFiles: Int

    enum CodingKeys: String, CodingKey {
        case restoredCheckpoint = "restored_checkpoint"
        case backupCheckpoint = "backup_checkpoint"
        case restoredFiles = "restored_files"
        case removedFiles = "removed_files"
    }

    public init(
        restoredCheckpoint: WorktreeCheckpoint,
        backupCheckpoint: WorktreeCheckpoint? = nil,
        restoredFiles: Int,
        removedFiles: Int
    ) {
        self.restoredCheckpoint = restoredCheckpoint
        self.backupCheckpoint = backupCheckpoint
        self.restoredFiles = restoredFiles
        self.removedFiles = removedFiles
    }
}

/// 赛马对比中单个参赛 Agent 的实时状态与指标
public struct RaceEntry: Codable, Hashable, Sendable {
    public let raceId: String
    public let worktreeId: String
    public let sessionId: String
    public let agentKind: AgentKind
    public let state: AgentState
    public let verifyStatus: VerifyStatus
    public let verifyOutput: String?
    public let durationMs: UInt64
    public let peakRssBytes: UInt64
    public let filesChanged: UInt32
    public let linesAdded: UInt32
    public let linesDeleted: UInt32
    public let estimatedCostUsd: Double?
    public let inputTokens: UInt64
    public let outputTokens: UInt64
    public let cacheReadTokens: UInt64

    enum CodingKeys: String, CodingKey {
        case raceId = "race_id"
        case worktreeId = "worktree_id"
        case sessionId = "session_id"
        case agentKind = "agent_kind"
        case state
        case verifyStatus = "verify_status"
        case verifyOutput = "verify_output"
        case durationMs = "duration_ms"
        case peakRssBytes = "peak_rss_bytes"
        case filesChanged = "files_changed"
        case linesAdded = "lines_added"
        case linesDeleted = "lines_deleted"
        case estimatedCostUsd = "estimated_cost_usd"
        case inputTokens = "input_tokens"
        case outputTokens = "output_tokens"
        case cacheReadTokens = "cache_read_tokens"
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.raceId = try container.decode(String.self, forKey: .raceId)
        self.worktreeId = try container.decode(String.self, forKey: .worktreeId)
        self.sessionId = try container.decode(String.self, forKey: .sessionId)
        self.agentKind = try container.decode(AgentKind.self, forKey: .agentKind)
        self.state = try container.decode(AgentState.self, forKey: .state)
        self.verifyStatus = try container.decode(VerifyStatus.self, forKey: .verifyStatus)
        self.verifyOutput = try container.decodeIfPresent(String.self, forKey: .verifyOutput)
        self.durationMs = try container.decode(UInt64.self, forKey: .durationMs)
        self.peakRssBytes = try container.decode(UInt64.self, forKey: .peakRssBytes)
        self.filesChanged = try container.decode(UInt32.self, forKey: .filesChanged)
        self.linesAdded = try container.decode(UInt32.self, forKey: .linesAdded)
        self.linesDeleted = try container.decode(UInt32.self, forKey: .linesDeleted)
        self.estimatedCostUsd = try container.decodeIfPresent(Double.self, forKey: .estimatedCostUsd)
        self.inputTokens = try container.decodeIfPresent(UInt64.self, forKey: .inputTokens) ?? 0
        self.outputTokens = try container.decodeIfPresent(UInt64.self, forKey: .outputTokens) ?? 0
        self.cacheReadTokens = try container.decodeIfPresent(UInt64.self, forKey: .cacheReadTokens) ?? 0
    }
}

/// 多模型并行赛马（Compare Race）任务组
public struct RaceGroup: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let repoId: String
    public let promptText: String
    public let baseRef: String
    public let verifyCmd: String?
    public let winnerWtId: String?
    public let status: RaceStatus
    public let entries: [RaceEntry]
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case repoId = "repo_id"
        case promptText = "prompt_text"
        case baseRef = "base_ref"
        case verifyCmd = "verify_cmd"
        case winnerWtId = "winner_wt_id"
        case status
        case entries
        case createdAt = "created_at"
    }
}

/// Agent 工具调用权限审批请求
public struct PermissionRequest: Codable, Hashable, Sendable, Identifiable {
    public let requestId: String
    public let sessionId: String
    public let worktreeId: String
    public let toolName: String
    public let description: String
    public let commandPreview: String?
    public let createdAt: Int64

    public var id: String { requestId }

    enum CodingKeys: String, CodingKey {
        case requestId = "request_id"
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case toolName = "tool_name"
        case description
        case commandPreview = "command_preview"
        case createdAt = "created_at"
    }

    public init(
        requestId: String,
        sessionId: String,
        worktreeId: String,
        toolName: String,
        description: String,
        commandPreview: String? = nil,
        createdAt: Int64
    ) {
        self.requestId = requestId
        self.sessionId = sessionId
        self.worktreeId = worktreeId
        self.toolName = toolName
        self.description = description
        self.commandPreview = commandPreview
        self.createdAt = createdAt
    }
}

/// Agent 状态变更事件载荷（`event.agent_state`）
public struct AgentStateEvent: Codable, Hashable, Sendable {
    public let sessionId: String
    public let worktreeId: String
    public let state: AgentState
    public let streamId: UInt32?
    public let updatedAt: Int64?

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case worktreeId = "worktree_id"
        case state
        case streamId = "stream_id"
        case updatedAt = "updated_at"
    }
}

/// PTY 重连环形缓冲重同步事件载荷（`event.pty_resync`）
public struct PtyResyncEvent: Codable, Hashable, Sendable {
    public let sessionId: String?
    public let streamId: UInt32
    public let reason: String?
    /// Base64 编码的环形缓冲原始终端字节快照
    public let dataBase64: String?
    /// 备选原始字节数组形式（兼容不同服务端序列化）
    public let bytes: [UInt8]?

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case streamId = "stream_id"
        case reason
        case dataBase64 = "data_base64"
        case bytes
    }

    /// 提取重同步历史缓冲字节
    public var decodedData: Data? {
        if let b64 = dataBase64, let data = Data(base64Encoded: b64) {
            return data
        }
        if let bytes {
            return Data(bytes)
        }
        return nil
    }
}

/// Chrome Design Mode 扩展网关当前状态（`extension.status`）
public struct ExtensionGatewayStatus: Codable, Hashable, Sendable {
    public let enabled: Bool
    public let listenAddr: String?
    public let pairingTokenActive: Bool

    enum CodingKeys: String, CodingKey {
        case enabled
        case listenAddr = "listen_addr"
        case pairingTokenActive = "pairing_token_active"
    }

    public init(enabled: Bool, listenAddr: String? = nil, pairingTokenActive: Bool) {
        self.enabled = enabled
        self.listenAddr = listenAddr
        self.pairingTokenActive = pairingTokenActive
    }
}

/// `extension.toggle` 按需启停本地扩展网关返回结果
public struct ExtensionGatewayToggleResult: Codable, Hashable, Sendable {
    public let enabled: Bool
    public let listenAddr: String?
    public let pairingToken: String?

    enum CodingKeys: String, CodingKey {
        case enabled
        case listenAddr = "listen_addr"
        case pairingToken = "pairing_token"
    }

    public init(enabled: Bool, listenAddr: String? = nil, pairingToken: String? = nil) {
        self.enabled = enabled
        self.listenAddr = listenAddr
        self.pairingToken = pairingToken
    }
}

/// Chrome Design Mode 选中元素的视口矩形尺寸与坐标
public struct DesignElementRect: Codable, Hashable, Sendable {
    public let x: Double
    public let y: Double
    public let width: Double
    public let height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

/// Chrome Design Mode 回传给 Coding Agent 的页面元素上下文载荷
public struct DesignContextPayload: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let pageUrl: String
    public let selector: String
    public let tagName: String
    public let textPreview: String
    public let rect: DesignElementRect?
    public let computedStyles: [String: String]
    public let htmlSnippet: String
    public let screenshotDataUrl: String?
    public let userNote: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case pageUrl = "page_url"
        case selector
        case tagName = "tag_name"
        case textPreview = "text_preview"
        case rect
        case computedStyles = "computed_styles"
        case htmlSnippet = "html_snippet"
        case screenshotDataUrl = "screenshot_data_url"
        case userNote = "user_note"
    }

    public init(
        worktreeId: String,
        pageUrl: String,
        selector: String,
        tagName: String,
        textPreview: String,
        rect: DesignElementRect? = nil,
        computedStyles: [String: String] = [:],
        htmlSnippet: String = "",
        screenshotDataUrl: String? = nil,
        userNote: String = ""
    ) {
        self.worktreeId = worktreeId
        self.pageUrl = pageUrl
        self.selector = selector
        self.tagName = tagName
        self.textPreview = textPreview
        self.rect = rect
        self.computedStyles = computedStyles
        self.htmlSnippet = htmlSnippet
        self.screenshotDataUrl = screenshotDataUrl
        self.userNote = userNote
    }
}

/// `design.send_context` RPC 注入结果
public struct DesignDispatchResult: Codable, Hashable, Sendable {
    public let worktreeId: String
    public let sessionId: String
    public let selector: String
    public let screenshotPath: String?
    public let promptSent: String

    enum CodingKeys: String, CodingKey {
        case worktreeId = "worktree_id"
        case sessionId = "session_id"
        case selector
        case screenshotPath = "screenshot_path"
        case promptSent = "prompt_sent"
    }

    public init(
        worktreeId: String,
        sessionId: String,
        selector: String,
        screenshotPath: String? = nil,
        promptSent: String
    ) {
        self.worktreeId = worktreeId
        self.sessionId = sessionId
        self.selector = selector
        self.screenshotPath = screenshotPath
        self.promptSent = promptSent
    }
}

// MARK: - Personal Bot 定时巡逻与零端口远程通道

/// Personal Bot 定时巡逻任务模型
public struct BotPatrolJob: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let prompt: String
    public let intervalMinutes: UInt32
    public let enabled: Bool
    public let notifyChannels: Bool
    public let lastRunAt: Int64?
    public let lastSummary: String?
    public let lastSuccess: Bool?
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case prompt
        case intervalMinutes = "interval_minutes"
        case enabled
        case notifyChannels = "notify_channels"
        case lastRunAt = "last_run_at"
        case lastSummary = "last_summary"
        case lastSuccess = "last_success"
        case createdAt = "created_at"
    }
}

/// 单次巡逻执行结果
public struct PatrolRunResult: Codable, Hashable, Sendable {
    public let patrol: BotPatrolJob
    public let assistantReply: String
    public let toolCallsCount: Int
    public let notifiedChannels: Int
    public let durationMs: UInt64

    enum CodingKeys: String, CodingKey {
        case patrol
        case assistantReply = "assistant_reply"
        case toolCallsCount = "tool_calls_count"
        case notifiedChannels = "notified_channels"
        case durationMs = "duration_ms"
    }
}

/// 零端口远程消息通道类型
public enum ChannelKind: String, Codable, Hashable, Sendable {
    case telegram
    case feishu
    case genericWebhook = "generic_webhook"
}

/// 远程通道配置（仅保留环境变量名，绝不存储明文密钥）
public struct RemoteChannelConfig: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let kind: ChannelKind
    public let enabled: Bool
    public let apiBaseUrl: String?
    public let tokenEnv: String?
    public let webhookUrlEnv: String?
    public let signingSecretEnv: String?
    public let allowedChatIds: [String]
    public let pollInbound: Bool
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case kind
        case enabled
        case apiBaseUrl = "api_base_url"
        case tokenEnv = "token_env"
        case webhookUrlEnv = "webhook_url_env"
        case signingSecretEnv = "signing_secret_env"
        case allowedChatIds = "allowed_chat_ids"
        case pollInbound = "poll_inbound"
        case createdAt = "created_at"
    }
}

/// 远程通道连通性测试结果
public struct ChannelTestResult: Codable, Hashable, Sendable {
    public let channelId: String
    public let kind: ChannelKind
    public let ok: Bool
    public let statusCode: UInt16?
    public let message: String

    enum CodingKeys: String, CodingKey {
        case channelId = "channel_id"
        case kind
        case ok
        case statusCode = "status_code"
        case message
    }
}

// MARK: - Personal Bot 总控协调大脑与记忆模型

/// Personal Bot 大脑推理提供方类型（双轨制、完全模型中立，绝不绑定 OpenAI）
public enum BotBrainProviderKind: String, Codable, Hashable, Sendable, CaseIterable {
    case localCli = "local_cli"
    case anthropic
    case gemini
    case ollama
    case customHttp = "custom_http"
    case deterministic

    /// 中文展示名称
    public var displayName: String {
        switch self {
        case .localCli: return "本地 CLI 免 Key"
        case .anthropic: return "Anthropic"
        case .gemini: return "Google Gemini"
        case .ollama: return "本地 Ollama"
        case .customHttp: return "自定义 HTTP"
        case .deterministic: return "离线确定性路由"
        }
    }
}

/// Personal Bot 大脑配置（仅保留环境变量名，绝不存储明文密钥）
public struct BotBrainConfig: Codable, Hashable, Sendable {
    public var provider: BotBrainProviderKind
    public var cliAgent: AgentKind?
    public var apiBaseUrl: String?
    public var apiKeyEnv: String?
    public var model: String?
    public var maxToolSteps: UInt32

    enum CodingKeys: String, CodingKey {
        case provider
        case cliAgent = "cli_agent"
        case apiBaseUrl = "api_base_url"
        case apiKeyEnv = "api_key_env"
        case model
        case maxToolSteps = "max_tool_steps"
    }

    public init(
        provider: BotBrainProviderKind = .localCli,
        cliAgent: AgentKind? = .claude,
        apiBaseUrl: String? = nil,
        apiKeyEnv: String? = nil,
        model: String? = nil,
        maxToolSteps: UInt32 = 6
    ) {
        self.provider = provider
        self.cliAgent = cliAgent
        self.apiBaseUrl = apiBaseUrl
        self.apiKeyEnv = apiKeyEnv
        self.model = model
        self.maxToolSteps = maxToolSteps
    }
}

/// Personal Bot 持久身份与分层记忆文档（`SOUL.md` + `MEMORY.md`）
public struct BotMemoryDocs: Codable, Hashable, Sendable {
    public let soulMd: String
    public let memoryMd: String
    public let botDir: String
    public let updatedAt: Int64

    enum CodingKeys: String, CodingKey {
        case soulMd = "soul_md"
        case memoryMd = "memory_md"
        case botDir = "bot_dir"
        case updatedAt = "updated_at"
    }

    public init(soulMd: String, memoryMd: String, botDir: String, updatedAt: Int64) {
        self.soulMd = soulMd
        self.memoryMd = memoryMd
        self.botDir = botDir
        self.updatedAt = updatedAt
    }
}

/// Personal Bot 对话消息角色
public enum BotMessageRole: String, Codable, Hashable, Sendable {
    case user
    case assistant
    case tool
    case system
}

/// Personal Bot 单次工具调用执行明细记录
public struct BotToolCallRecord: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let toolName: String
    public let argumentsJson: String
    public let outputSummary: String
    public let success: Bool
    public let durationMs: UInt64

    enum CodingKeys: String, CodingKey {
        case id
        case toolName = "tool_name"
        case argumentsJson = "arguments_json"
        case outputSummary = "output_summary"
        case success
        case durationMs = "duration_ms"
    }

    public init(
        id: String,
        toolName: String,
        argumentsJson: String,
        outputSummary: String,
        success: Bool,
        durationMs: UInt64
    ) {
        self.id = id
        self.toolName = toolName
        self.argumentsJson = argumentsJson
        self.outputSummary = outputSummary
        self.success = success
        self.durationMs = durationMs
    }
}

/// Personal Bot 单条持久对话消息
public struct BotMessage: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let role: BotMessageRole
    public let content: String
    public let source: String
    public let toolCalls: [BotToolCallRecord]
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case role
        case content
        case source
        case toolCalls = "tool_calls"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        role: BotMessageRole,
        content: String,
        source: String,
        toolCalls: [BotToolCallRecord] = [],
        createdAt: Int64
    ) {
        self.id = id
        self.role = role
        self.content = content
        self.source = source
        self.toolCalls = toolCalls
        self.createdAt = createdAt
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try container.decode(String.self, forKey: .id)
        self.role = try container.decode(BotMessageRole.self, forKey: .role)
        self.content = try container.decode(String.self, forKey: .content)
        self.source = try container.decode(String.self, forKey: .source)
        self.toolCalls = try container.decodeIfPresent([BotToolCallRecord].self, forKey: .toolCalls) ?? []
        self.createdAt = try container.decode(Int64.self, forKey: .createdAt)
    }
}

/// `bot.chat` RPC 返回结果
public struct BotChatResult: Codable, Hashable, Sendable {
    public let userMessage: BotMessage
    public let assistantMessage: BotMessage
    public let toolCalls: [BotToolCallRecord]
    public let providerUsed: String

    enum CodingKeys: String, CodingKey {
        case userMessage = "user_message"
        case assistantMessage = "assistant_message"
        case toolCalls = "tool_calls"
        case providerUsed = "provider_used"
    }

    public init(
        userMessage: BotMessage,
        assistantMessage: BotMessage,
        toolCalls: [BotToolCallRecord],
        providerUsed: String
    ) {
        self.userMessage = userMessage
        self.assistantMessage = assistantMessage
        self.toolCalls = toolCalls
        self.providerUsed = providerUsed
    }
}

// MARK: - KeelDive 桌面执行臂跨端桥接模型

/// macOS `KeelDive` 执行端连接与权限状态（`dive.status` / `dive.register_executor`）
public struct DiveExecutorStatus: Codable, Hashable, Sendable {
    public let connected: Bool
    public let clientId: UInt64?
    public let accessibilityGranted: Bool
    public let screenRecordingGranted: Bool
    public let dryRunDefault: Bool
    public let isAborted: Bool
    public let privacyBlacklistCount: Int
    public let recentActionsCount: UInt64
    public let updatedAt: Int64

    enum CodingKeys: String, CodingKey {
        case connected
        case clientId = "client_id"
        case accessibilityGranted = "accessibility_granted"
        case screenRecordingGranted = "screen_recording_granted"
        case dryRunDefault = "dry_run_default"
        case isAborted = "is_aborted"
        case privacyBlacklistCount = "privacy_blacklist_count"
        case recentActionsCount = "recent_actions_count"
        case updatedAt = "updated_at"
    }

    public init(
        connected: Bool,
        clientId: UInt64? = nil,
        accessibilityGranted: Bool,
        screenRecordingGranted: Bool,
        dryRunDefault: Bool,
        isAborted: Bool,
        privacyBlacklistCount: Int,
        recentActionsCount: UInt64,
        updatedAt: Int64
    ) {
        self.connected = connected
        self.clientId = clientId
        self.accessibilityGranted = accessibilityGranted
        self.screenRecordingGranted = screenRecordingGranted
        self.dryRunDefault = dryRunDefault
        self.isAborted = isAborted
        self.privacyBlacklistCount = privacyBlacklistCount
        self.recentActionsCount = recentActionsCount
        self.updatedAt = updatedAt
    }
}

/// 通过 UDS 下发给 macOS `KeelDive` 执行端的指令类型
public enum DiveCommandKind: String, Codable, Hashable, Sendable {
    case observe
    case execute
    case abort
}

/// 通过 `event.dive_command` 推送给已注册 `Keel.app` 的指令信封
public struct DiveCommandEnvelope: Codable, Hashable, Sendable {
    public let requestId: String
    public let command: DiveCommandKind
    public let payload: JSONValue
    public let timeoutMs: UInt64

    enum CodingKeys: String, CodingKey {
        case requestId = "request_id"
        case command
        case payload
        case timeoutMs = "timeout_ms"
    }

    public init(
        requestId: String,
        command: DiveCommandKind,
        payload: JSONValue = .object([:]),
        timeoutMs: UInt64
    ) {
        self.requestId = requestId
        self.command = command
        self.payload = payload
        self.timeoutMs = timeoutMs
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.requestId = try container.decode(String.self, forKey: .requestId)
        self.command = try container.decode(DiveCommandKind.self, forKey: .command)
        self.payload = try container.decodeIfPresent(JSONValue.self, forKey: .payload) ?? .object([:])
        self.timeoutMs = try container.decode(UInt64.self, forKey: .timeoutMs)
    }
}

/// 持久化落库至 SQLite `dive_audit_logs` 的桌面动作审计记录
public struct DiveAuditRecord: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let requestId: String
    public let command: DiveCommandKind
    public let summary: String
    public let dryRun: Bool
    public let executed: Bool
    public let aborted: Bool
    public let riskLevel: String
    public let createdAt: Int64

    enum CodingKeys: String, CodingKey {
        case id
        case requestId = "request_id"
        case command
        case summary
        case dryRun = "dry_run"
        case executed
        case aborted
        case riskLevel = "risk_level"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        requestId: String,
        command: DiveCommandKind,
        summary: String,
        dryRun: Bool,
        executed: Bool,
        aborted: Bool,
        riskLevel: String,
        createdAt: Int64
    ) {
        self.id = id
        self.requestId = requestId
        self.command = command
        self.summary = summary
        self.dryRun = dryRun
        self.executed = executed
        self.aborted = aborted
        self.riskLevel = riskLevel
        self.createdAt = createdAt
    }
}

// MARK: - JSON-RPC 2.0 基础信令与方法常量

/// JSON-RPC 2.0 协议版本与常量
public enum RpcConstants {
    public static let version = "2.0"

    /// 标准错误码
    public enum ErrorCode {
        public static let parseError: Int32 = -32700
        public static let invalidRequest: Int32 = -32600
        public static let methodNotFound: Int32 = -32601
        public static let invalidParams: Int32 = -32602
        public static let internalError: Int32 = -32603
    }

    /// Keel JSON-RPC 2.0 全部方法名常量（与 Rust `rpc::methods` 一一对应）
    public enum Method {
        public static let daemonPing = "daemon.ping"
        public static let daemonInfo = "daemon.info"
        public static let daemonAvailableAgents = "daemon.available_agents"

        public static let repoAdd = "repo.add"
        public static let repoList = "repo.list"
        public static let repoRemove = "repo.remove"

        public static let worktreeList = "worktree.list"
        public static let worktreeCreate = "worktree.create"
        public static let worktreeArchive = "worktree.archive"
        public static let worktreeConflictRadar = "worktree.conflict_radar"
        public static let worktreeSyncBase = "worktree.sync_base"

        public static let sessionSpawn = "session.spawn"
        public static let sessionAttach = "session.attach"
        public static let sessionDetach = "session.detach"
        public static let sessionSuspend = "session.suspend"
        public static let sessionResume = "session.resume"
        public static let sessionQueuePrompt = "session.queue_prompt"
        public static let sessionListQueue = "session.list_queue"
        public static let sessionRemoveQueuedPrompt = "session.remove_queued_prompt"
        public static let sessionPromoteQueuedPrompt = "session.promote_queued_prompt"
        public static let sessionClearQueue = "session.clear_queue"

        public static let gitStatus = "git.status"
        public static let gitDiff = "git.diff"
        public static let gitLog = "git.log"
        public static let gitCommit = "git.commit"
        public static let gitMergeToBase = "git.merge_to_base"
        public static let gitPush = "git.push"
        public static let gitCreatePr = "git.create_pr"
        public static let gitPrChecks = "git.pr_checks"
        public static let gitFeedCiToAgent = "git.feed_ci_to_agent"

        public static let reviewAddAnnotation = "review.add_annotation"
        public static let reviewList = "review.list"
        public static let reviewUpdate = "review.update"
        public static let reviewDelete = "review.delete"
        public static let reviewDispatchToAgent = "review.dispatch_to_agent"

        public static let compareCreateRace = "compare.create_race"
        public static let compareStatus = "compare.status"
        public static let compareRunVerify = "compare.run_verify"
        public static let comparePickWinner = "compare.pick_winner"

        public static let permissionRespond = "permission.respond"
        public static let memorySummary = "memory.summary"
        public static let costSummary = "cost.summary"
        public static let extensionStatus = "extension.status"
        public static let extensionToggle = "extension.toggle"
        public static let designSendContext = "design.send_context"

        public static let checkpointCreate = "checkpoint.create"
        public static let checkpointList = "checkpoint.list"
        public static let checkpointDiff = "checkpoint.diff"
        public static let checkpointRestore = "checkpoint.restore"
        public static let checkpointDelete = "checkpoint.delete"

        public static let botChat = "bot.chat"
        public static let botHistory = "bot.history"
        public static let botClearHistory = "bot.clear_history"
        public static let botGetMemory = "bot.get_memory"
        public static let botUpdateMemory = "bot.update_memory"
        public static let botGetConfig = "bot.get_config"
        public static let botSetConfig = "bot.set_config"

        public static let botPatrolCreate = "bot.patrol_create"
        public static let botPatrolList = "bot.patrol_list"
        public static let botPatrolToggle = "bot.patrol_toggle"
        public static let botPatrolRunNow = "bot.patrol_run_now"
        public static let botPatrolDelete = "bot.patrol_delete"

        public static let channelUpsert = "channel.upsert"
        public static let channelList = "channel.list"
        public static let channelDelete = "channel.delete"
        public static let channelTest = "channel.test"

        public static let diveRegisterExecutor = "dive.register_executor"
        public static let diveStatus = "dive.status"
        public static let diveObserve = "dive.observe"
        public static let diveExecute = "dive.execute"
        public static let diveAbort = "dive.abort"
        public static let diveReportResult = "dive.report_result"
        public static let diveAuditLog = "dive.audit_log"
    }

    /// Keel 服务端主动推送事件常量（与 Rust `rpc::events` 一一对应）
    public enum Event {
        public static let agentState = "event.agent_state"
        public static let processMetrics = "event.process_metrics"
        public static let globalMemory = "event.global_memory"
        public static let gitChanged = "event.git_changed"
        public static let permissionRequested = "event.permission_requested"
        public static let ptyResync = "event.pty_resync"
        public static let raceUpdated = "event.race_updated"
        public static let queueUpdated = "event.queue_updated"
        public static let checkpointCreated = "event.checkpoint_created"
        public static let costUpdated = "event.cost_updated"
        public static let designContextReceived = "event.design_context_received"
        public static let botMessage = "event.bot_message"
        public static let patrolCompleted = "event.patrol_completed"
        public static let channelMessage = "event.channel_message"
        public static let diveCommand = "event.dive_command"
        public static let diveStatusUpdated = "event.dive_status_updated"
    }
}

/// JSON-RPC 2.0 请求/响应关联 ID（无标签联合：整数或字符串）
public enum RpcId: Codable, Hashable, Sendable {
    case number(Int64)
    case string(String)

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        // 优先拦截布尔值，避免 Foundation 桥接将 true/false 误判为整数
        if (try? container.decode(Bool.self)) != nil {
            throw DecodingError.typeMismatch(
                RpcId.self,
                DecodingError.Context(
                    codingPath: decoder.codingPath,
                    debugDescription: "RpcId 不接受布尔值"
                )
            )
        }
        if let num = try? container.decode(Int64.self) {
            self = .number(num)
        } else if let str = try? container.decode(String.self) {
            self = .string(str)
        } else {
            throw DecodingError.typeMismatch(
                RpcId.self,
                DecodingError.Context(
                    codingPath: decoder.codingPath,
                    debugDescription: "RpcId 必须为整数或字符串"
                )
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .number(let num):
            try container.encode(num)
        case .string(let str):
            try container.encode(str)
        }
    }
}

/// JSON-RPC 2.0 请求体
public struct RpcRequest: Codable, Hashable, Sendable {
    public let jsonrpc: String
    public let id: RpcId
    public let method: String
    public let params: JSONValue?

    public init(id: RpcId, method: String, params: JSONValue? = nil) {
        self.jsonrpc = RpcConstants.version
        self.id = id
        self.method = method
        self.params = params
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(jsonrpc, forKey: .jsonrpc)
        try container.encode(id, forKey: .id)
        try container.encode(method, forKey: .method)
        try container.encodeIfPresent(params, forKey: .params)
    }

    enum CodingKeys: String, CodingKey {
        case jsonrpc
        case id
        case method
        case params
    }
}

/// JSON-RPC 2.0 错误详情对象
public struct RpcError: Codable, Hashable, Sendable, Error {
    public let code: Int32
    public let message: String
    public let data: JSONValue?

    public init(code: Int32, message: String, data: JSONValue? = nil) {
        self.code = code
        self.message = message
        self.data = data
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(code, forKey: .code)
        try container.encode(message, forKey: .message)
        try container.encodeIfPresent(data, forKey: .data)
    }

    enum CodingKeys: String, CodingKey {
        case code
        case message
        case data
    }
}

/// JSON-RPC 2.0 响应体
public struct RpcResponse: Codable, Hashable, Sendable {
    public let jsonrpc: String
    public let id: RpcId?
    public let result: JSONValue?
    public let error: RpcError?

    public init(jsonrpc: String = RpcConstants.version, id: RpcId?, result: JSONValue?, error: RpcError?) {
        self.jsonrpc = jsonrpc
        self.id = id
        self.result = result
        self.error = error
    }

    public static func ok(id: RpcId, result: JSONValue) -> RpcResponse {
        RpcResponse(jsonrpc: RpcConstants.version, id: id, result: result, error: nil)
    }

    public static func err(id: RpcId?, error: RpcError) -> RpcResponse {
        RpcResponse(jsonrpc: RpcConstants.version, id: id, result: nil, error: error)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(jsonrpc, forKey: .jsonrpc)
        try container.encode(id, forKey: .id)
        try container.encodeIfPresent(result, forKey: .result)
        try container.encodeIfPresent(error, forKey: .error)
    }

    enum CodingKeys: String, CodingKey {
        case jsonrpc
        case id
        case result
        case error
    }
}

/// JSON-RPC 2.0 单向推送通知（无 `id` 字段）
public struct RpcNotification: Codable, Hashable, Sendable {
    public let jsonrpc: String
    public let method: String
    public let params: JSONValue?

    public init(method: String, params: JSONValue? = nil) {
        self.jsonrpc = RpcConstants.version
        self.method = method
        self.params = params
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(jsonrpc, forKey: .jsonrpc)
        try container.encode(method, forKey: .method)
        try container.encodeIfPresent(params, forKey: .params)
    }

    enum CodingKeys: String, CodingKey {
        case jsonrpc
        case method
        case params
    }
}

/// 区分入站 `RpcJson` 帧是响应还是单向事件通知
public enum IncomingRpcMessage: Hashable, Sendable {
    case response(RpcResponse)
    case notification(RpcNotification)

    /// 从原始 JSON 字节解析为响应或服务端推送事件
    public static func decode(from data: Data) throws -> IncomingRpcMessage {
        let decoder = JSONDecoder()
        // 先检查是否包含 "method" 且没有 "id"，以精确区分 Notification 与 Response
        let raw = try decoder.decode(JSONValue.self, from: data)
        if case .object(let map) = raw {
            if map["method"] != nil && map["id"] == nil {
                let notification = try decoder.decode(RpcNotification.self, from: data)
                return .notification(notification)
            }
        }
        let response = try decoder.decode(RpcResponse.self, from: data)
        return .response(response)
    }
}

/// 辅助格式化字节数为易读的 MB/GB 字符串
public func formatBytesMB(_ bytes: UInt64) -> String {
    let mb = Double(bytes) / (1024.0 * 1024.0)
    if mb >= 1024.0 {
        return String(format: "%.2f GB", mb / 1024.0)
    } else if mb >= 10.0 {
        return String(format: "%.0f MB", mb)
    } else {
        return String(format: "%.1f MB", mb)
    }
}

/// 辅助格式化美元费用为紧凑字符串（如 `$0.42` / `$0.185`）
public func formatCostUsd(_ usd: Double) -> String {
    guard usd.isFinite, usd > 0 else {
        return "$0.00"
    }
    if usd < 0.1 {
        return String(format: "$%.3f", usd)
    }
    return String(format: "$%.2f", usd)
}

/// 辅助格式化 Token 数为紧凑字符串（如 `12.4k` / `1.20m`）
public func formatTokensCompact(_ tokens: UInt64) -> String {
    if tokens >= 1_000_000 {
        return String(format: "%.2fm", Double(tokens) / 1_000_000.0)
    } else if tokens >= 1_000 {
        return String(format: "%.1fk", Double(tokens) / 1_000.0)
    }
    return "\(tokens)"
}
